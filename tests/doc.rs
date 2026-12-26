//! `leash doc`: a page for each module and an index, from the program as
//! the loader reads it; `leash doc --check`: the public declarations that
//! say nothing of themselves.

use std::path::{Path, PathBuf};
use std::process::Command;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-doc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn leash(args: &[&str]) -> (Option<i32>, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .output()
        .unwrap();
    (
        o.status.code(),
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    )
}

fn write(dir: &Path, file: &str, text: &str) {
    let p = dir.join(file);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A program of three files and a module: an agent, an api, a workflow
/// whose `///` holds markup, a type with documented fields, an enum, a
/// public task, a private fn, and a public fn with no `///`.
fn program(name: &str, undocumented: bool) -> PathBuf {
    let dir = folder(name);
    write(
        &dir,
        "main.leash",
        r#"// The desk.

use roles { owner }

/// The model that writes replies.
agent writer {
  provider: anthropic
  model:    "some-model"
  key:      DESK_SECRET_KEY
}

/// The shop's orders.
api shop {
  url: SHOP_URL
  tool find(order: Text) -> Text   get "/orders/{order}"  "Find an order."
  tool refund(order: Text, cents: Int) -> Text   once post "/orders/{order}/refund"  "Refund an order, in cents."
}

/// Answers a customer. <script>alert(1)</script>
workflow main(ticket: Ticket) -> Text {
  agent: writer
  run tasks::classify(ticket) -> kind
  return kind
}

/// Every weekday morning.
workflow morning() -> Text {
  schedule cron "0 9 * * 1-5" as owner
  return "ok"
}

test "it classifies" {
  run main(ticket: Ticket { customer: "Ana", body: "where is it" }) as owner
  task tasks::classify returns "other"
  expect done
}
"#,
    );
    write(
        &dir,
        "types.leash",
        r#"/// A message from a customer.
type Ticket {
  /// Who wrote it.
  customer: Text
  body: Text untrusted  /// what they wrote
}

/// How it ended.
enum Outcome {
  /// The reply went out.
  Sent(to: Text)
  Skipped
}
"#,
    );
    let bare = if undocumented {
        "public fn bare() -> Int = 1\n"
    } else {
        "/// One, always.\npublic fn bare() -> Int = 1\n"
    };
    write(
        &dir,
        "tasks/classify.leash",
        &format!(
            r#"/// What kind of message it is: one word.
public task classify(ticket: Ticket) -> kind: Text {{
  goal: "Refund, delivery or other? {{ticket.body}}"
  ensure kind == "refund" || kind == "other" else "one word"
}}

fn helper(n: Int) -> Int = n + 1

{bare}"#
        ),
    );
    dir
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Every file of a folder, by name, with what it holds.
fn all_files(dir: &Path) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().to_string(),
                read(&p),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn markdown_pages_hold_signatures_docs_places_and_links() {
    let dir = program("md", true);
    let (code, out, err) = leash(&["doc", dir.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{out}{err}");
    // The default folder, and the index's path said at the end.
    let docs = dir.join(".leash").join("doc");
    assert_eq!(out.trim(), docs.join("index.md").display().to_string());
    let names: Vec<String> = all_files(&docs).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["index.md", "program.md", "tasks.classify.md"]);

    let index = read(&docs.join("index.md"));
    assert!(
        index.contains("- [`tasks::classify`](tasks.classify.md)"),
        "{index}"
    );
    assert!(index.contains("task [`classify`](tasks.classify.md#task-classify) (public): What kind of message it is: one word."), "{index}");

    let top = read(&docs.join("program.md"));
    // A workflow: its signature as written, its `///`, its place.
    assert!(
        top.contains("```leash\nworkflow main(ticket: Ticket) -> Text\n```"),
        "{top}"
    );
    assert!(top.contains("Answers a customer."), "{top}");
    assert!(top.contains("`main.leash:20`"), "{top}");
    // A type named in a signature links to where it is declared.
    assert!(
        top.contains("Types: [`Ticket`](program.md#type-Ticket)"),
        "{top}"
    );
    assert!(top.contains("<a id=\"type-Ticket\"></a>"), "{top}");
    // A type's fields with what their `///` say, before or after them.
    assert!(top.contains("- `customer: Text`: Who wrote it."), "{top}");
    assert!(
        top.contains("- `body: Text` (untrusted): what they wrote"),
        "{top}"
    );
    // An enum's variants.
    assert!(top.contains("### enum `Outcome`"), "{top}");
    assert!(
        top.contains("- `Sent(to: Text)`: The reply went out."),
        "{top}"
    );
    assert!(top.contains("- `Skipped`\n"), "{top}");
    // An agent: its provider and model, never its key.
    assert!(top.contains("- provider: `anthropic`"), "{top}");
    assert!(top.contains("- model: `some-model`"), "{top}");
    assert!(
        !top.contains("DESK_SECRET_KEY") && !index.contains("DESK_SECRET_KEY"),
        "{top}"
    );
    // An api: each tool with its inputs, output, and whether it acts.
    assert!(top.contains("### api `shop`"), "{top}");
    assert!(
        top.contains("- `find(order: Text) -> Text` (get /orders/{order}, reads): Find an order."),
        "{top}"
    );
    assert!(
        top.contains(
            "- `refund(order: Text, cents: Int) -> Text` (post /orders/{order}/refund, acts, once)"
        ),
        "{top}"
    );
    assert!(top.contains("### role `owner`"), "{top}");
    // A schedule, with the workflow it begins.
    assert!(
        top.contains("- schedule: `cron \"0 9 * * 1-5\" as owner`"),
        "{top}"
    );
    assert!(top.contains("### schedule `morning`"), "{top}");
    assert!(
        top.contains("```leash\nschedule cron \"0 9 * * 1-5\" as owner\n```"),
        "{top}"
    );

    let module = read(&docs.join("tasks.classify.md"));
    assert!(module.contains("# Module `tasks::classify`"), "{module}");
    assert!(module.contains("### task `classify` · public"), "{module}");
    assert!(
        module.contains("public task classify(ticket: Ticket) -> kind: Text\n"),
        "{module}"
    );
    assert!(module.contains("`tasks/classify.leash:2`"), "{module}");
    assert!(
        module.contains("Types: [`Ticket`](program.md#type-Ticket)"),
        "{module}"
    );
    // A private fn is the program's own, and is shown, not as public.
    assert!(module.contains("### fn `helper`\n"), "{module}");
    assert!(module.contains("fn helper(n: Int) -> Int\n"), "{module}");
}

#[test]
fn html_is_a_small_static_site_with_every_text_escaped() {
    let dir = program("html", true);
    let out_dir = dir.join("site");
    let (code, out, err) = leash(&[
        "doc",
        dir.to_str().unwrap(),
        "--format",
        "html",
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(out.trim().ends_with("index.html"), "{out}");
    let names: Vec<String> = all_files(&out_dir).into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        [
            "index.html",
            "program.html",
            "style.css",
            "tasks.classify.html"
        ]
    );
    let top = read(&out_dir.join("program.html"));
    assert!(!top.contains("<script>"), "{top}");
    assert!(
        top.contains("Answers a customer. &lt;script&gt;alert(1)&lt;/script&gt;"),
        "{top}"
    );
    assert!(
        top.contains("<link rel=\"stylesheet\" href=\"style.css\">"),
        "{top}"
    );
    // A type named in a signature is a link to it.
    assert!(top.contains("<pre>workflow main(ticket: <a href=\"program.html#type-Ticket\">Ticket</a>) -&gt; Text</pre>"), "{top}");
    assert!(top.contains("<section id=\"type-Ticket\">"), "{top}");
    // Nothing from elsewhere, no script.
    for (name, text) in all_files(&out_dir) {
        assert!(!text.contains("<script"), "{name}");
        assert!(
            !text.contains("http://") && !text.contains("https://"),
            "{name}: {text}"
        );
    }
}

#[test]
fn check_lists_the_public_declarations_with_no_doc() {
    let dir = program("check", true);
    let (code, out, _) = leash(&["doc", "--check", dir.to_str().unwrap()]);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("tasks/classify.leash:9: public fn `tasks::classify::bare` has no `///`"),
        "{out}"
    );
    assert!(out.contains("1 public declaration with no `///`"), "{out}");
    // Nothing is written.
    assert!(!dir.join(".leash").join("doc").exists());
    // A private fn with no `///` is not one of them.
    assert!(!out.contains("helper"), "{out}");

    let dir = program("check-ok", false);
    let (code, out, _) = leash(&["doc", dir.to_str().unwrap(), "--check"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("every public declaration says what it is for"),
        "{out}"
    );
}

#[test]
fn the_same_program_gives_the_same_pages() {
    let dir = program("same", true);
    for format in ["md", "html"] {
        let a = dir.join(format!("a-{format}"));
        let b = dir.join(format!("b-{format}"));
        for out in [&a, &b] {
            let (code, _, err) = leash(&[
                "doc",
                dir.to_str().unwrap(),
                "--format",
                format,
                "--out",
                out.to_str().unwrap(),
            ]);
            assert_eq!(code, Some(0), "{err}");
        }
        assert_eq!(all_files(&a), all_files(&b));
    }
}

#[test]
fn a_package_shows_its_public_names_under_its_own_name() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let out_dir = folder("packages");
    let (code, out, err) = leash(&[
        "doc",
        examples.join("packages").to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(0), "{out}{err}");
    let names: Vec<String> = all_files(&out_dir).into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        [
            "calendar.md",
            "greetings.md",
            "greetings.tasks.welcome.md",
            "index.md",
            "program.md"
        ]
    );
    let index = read(&out_dir.join("index.md"));
    assert!(
        index.contains("## Packages\n\n### `calendar`\n\nFrom `lib/calendar`.")
            && index.contains("### `greetings`\n\nFrom `lib/greetings`."),
        "{index}"
    );
    let welcome = read(&out_dir.join("greetings.tasks.welcome.md"));
    assert!(welcome.contains("In the package `greetings`."), "{welcome}");
    assert!(
        welcome.contains("public task welcome(name: Text) -> note: Text"),
        "{welcome}"
    );
    assert!(
        welcome.contains("`lib/greetings/tasks/welcome.leash:2`"),
        "{welcome}"
    );
    let top = read(&out_dir.join("greetings.md"));
    assert!(top.contains("public fn signature() -> Text"), "{top}");
    // The package's own agent is its own, not a name of the program.
    assert!(!top.contains("agent `own`"), "{top}");
}

#[test]
fn the_welcome_example_is_documented() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let out_dir = folder("welcome");
    let (code, out, err) = leash(&[
        "doc",
        examples.join("welcome").to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(0), "{out}{err}");
    let top = read(&out_dir.join("program.md"));
    assert!(
        top.contains("workflow welcome(name: Text, company: Text) -> Text"),
        "{top}"
    );
    assert!(top.contains("### agent `writer`"), "{top}");
    assert!(!top.contains("ANTHROPIC_API_KEY"), "{top}");
    let (code, _, err) = leash(&[
        "doc",
        examples.join("welcome").to_str().unwrap(),
        "--format",
        "html",
        "--out",
        out_dir.join("html").to_str().unwrap(),
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out_dir.join("html").join("index.html").is_file());
}

#[test]
fn a_program_the_compiler_refuses_has_no_pages() {
    let dir = folder("refused");
    write(
        &dir,
        "main.leash",
        "workflow main() -> Text {\n  return nope\n}\n",
    );
    let (code, _, err) = leash(&["doc", dir.to_str().unwrap()]);
    assert_eq!(code, Some(1), "{err}");
    assert!(!dir.join(".leash").join("doc").exists());
}
