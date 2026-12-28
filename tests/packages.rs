//! Packages: the code of another repository, reached by a name. Each test
//! makes its own git repositories in a folder of its own (`git init`, a
//! commit, a tag) and fetches them by a `file://` address: nothing here goes
//! to the network, and no model is asked.

use std::path::{Path, PathBuf};
use std::process::Command;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-packages-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Leash tests",
            "-c",
            "user.email=tests@leash.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A git repository holding `files`, committed and tagged `tag`.
fn repo(at: &Path, files: &[(&str, &str)], tag: &str) {
    std::fs::create_dir_all(at).unwrap();
    git(at, &["init", "-q", "-b", "main"]);
    commit(at, files, tag);
}

fn commit(at: &Path, files: &[(&str, &str)], tag: &str) {
    write(at, files);
    git(at, &["add", "-A"]);
    git(at, &["commit", "-q", "-m", tag]);
    git(at, &["tag", tag]);
}

fn leash(dir: &Path, args: &[&str]) -> (i32, String) {
    // The machine's cache of packages, this run's own: a test reads none
    // another run of the suite left.
    let shared = std::env::temp_dir().join(format!("leash-packages-{}-shared", std::process::id()));
    leash_sharing(dir, args, &shared)
}

fn leash_sharing(dir: &Path, args: &[&str], shared: &Path) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(dir)
        .env("LEASH_PACKAGES", shared)
        .env_remove("ANTHROPIC_API_KEY")
        .args(args)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    (o.status.code().unwrap_or(-1), text)
}

fn url(p: &Path) -> String {
    let p = p.display().to_string().replace('\\', "/");
    // On Windows a path begins with a drive: `file:///C:/work`.
    format!("file://{}{p}", if p.starts_with('/') { "" } else { "/" })
}

const LIB_MAIN: &str =
    "// A library: tasks for a support desk, and no workflow.\npublic type Ticket { body: Text }\n";

const CLASSIFY: &str = r#"public task classify(body: Text untrusted) -> kind: Text {
  goal: "Is this message about a refund or a delivery? Answer refund or delivery. The message: {body}"
  ensure kind == "refund" || kind == "delivery" else "refund or delivery"
}
"#;

const SECRET: &str = r#"task secret(body: Text untrusted) -> kind: Text {
  goal: "One word about {body}"
  ensure kind.words == 1 else "one word"
}
"#;

/// A program that reads `support` at `at`, runs its `classify` and scripts
/// it in a test. `run` is what its workflow runs.
fn program(source: &str, at: &str, run: &str) -> String {
    format!(
        r#"package support from "{source}" at "{at}"

use roles {{ owner }}

agent care {{
  provider: http
  url:      "http://agent.invalid"
}}

workflow main(body: Text) -> Text {{
  agent: care
  run {run}(body) -> kind
  return kind
}}

test "the package's task is scripted" {{
  run main(body: "where is my parcel") as owner
  task {run} returns "delivery"
  expect done
  expect result == "delivery"
}}
"#
    )
}

/// A package `support` in git, tagged v1.0.0, and a program beside it.
fn setup(name: &str) -> (PathBuf, PathBuf) {
    let d = dir(name);
    let lib = d.join("support");
    repo(
        &lib,
        &[
            ("main.leash", LIB_MAIN),
            ("tasks/classify.leash", CLASSIFY),
            ("tasks/secret.leash", SECRET),
        ],
        "v1.0.0",
    );
    let prog = d.join("prog");
    write(
        &prog,
        &[(
            "main.leash",
            &program(&url(&lib), "v1.0.0", "support::tasks::classify"),
        )],
    );
    (lib, prog)
}

/// Git for Windows is set up to hand out files with other line ends than were
/// committed. What is locked is the hash of the files, the same everywhere.
#[test]
fn a_package_is_the_same_files_however_git_is_set_up() {
    let (_, prog) = setup("ends");
    let (code, said) = leash(&prog, &["fetch"]);
    assert_eq!(code, 0, "{said}");
    let config = prog.parent().unwrap().join("gitconfig");
    std::fs::write(&config, "[core]\n\tautocrlf = true\n").unwrap();
    std::fs::remove_dir_all(prog.join(".leash")).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(&prog)
        .env("LEASH_PACKAGES", prog.parent().unwrap().join("none yet"))
        .env("GIT_CONFIG_GLOBAL", &config)
        .arg("fetch")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{said}");
    let (code, said) = leash(&prog, &["test", "."]);
    assert_eq!(code, 0, "{said}");
}

fn lock(prog: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(prog.join("packages.lock")).unwrap()).unwrap()
}

#[test]
fn a_tag_is_fetched_at_its_commit_locked_and_its_public_task_run_and_scripted() {
    let (lib, prog) = setup("fetch");
    // Not fetched: refused, with what to do.
    let (code, said) = leash(&prog, &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("the package `support` is not fetched"),
        "{said}"
    );
    assert!(said.contains("leash fetch"), "{said}");

    let (code, said) = leash(&prog, &["fetch"]);
    assert_eq!(code, 0, "{said}");
    let commit = git(&lib, &["rev-parse", "v1.0.0^{commit}"]);
    let l = lock(&prog);
    let entry = &l["packages"]["support"];
    assert_eq!(entry["commit"], commit.as_str(), "{l}");
    assert_eq!(entry["at"], "v1.0.0");
    assert_eq!(entry["source"], url(&lib).as_str());
    assert_eq!(entry["sha256"].as_str().unwrap().len(), 64);
    let cached = prog
        .join(".leash/packages")
        .join(format!("support-{commit}"));
    assert!(cached.join("tasks/classify.leash").is_file());
    assert!(
        !cached.join(".git").exists(),
        "a fetched package is its files, not a clone"
    );

    let (code, said) = leash(&prog, &["check", "."]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash(&prog, &["test", "."]);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");

    // Fetched again with nothing changed: the lock is kept, nothing moves.
    let before = std::fs::read_to_string(prog.join("packages.lock")).unwrap();
    let (code, said) = leash(&prog, &["fetch", "."]);
    assert!(code == 0 && said.contains("fetched before"), "{said}");
    assert_eq!(
        before,
        std::fs::read_to_string(prog.join("packages.lock")).unwrap()
    );
}

#[test]
fn check_and_test_read_the_cache_and_never_the_network() {
    let (lib, prog) = setup("offline");
    let (code, said) = leash(&prog, &["fetch"]);
    assert_eq!(code, 0, "{said}");
    // The repository is gone: what was fetched is all there is.
    std::fs::rename(&lib, lib.with_file_name("support-moved")).unwrap();
    let (code, said) = leash(&prog, &["check", "."]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash(&prog, &["test", "."]);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
}

#[test]
fn a_fetched_file_that_was_changed_is_refused_until_fetched_again() {
    let (_lib, prog) = setup("tamper");
    assert_eq!(leash(&prog, &["fetch"]).0, 0);
    let commit = lock(&prog)["packages"]["support"]["commit"]
        .as_str()
        .unwrap()
        .to_string();
    let file = prog
        .join(".leash/packages")
        .join(format!("support-{commit}"))
        .join("tasks/classify.leash");
    let changed = std::fs::read_to_string(&file)
        .unwrap()
        .replace("refund or delivery\"", "anything\"");
    std::fs::write(&file, changed).unwrap();
    let (code, said) = leash(&prog, &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("are not the ones fetched"), "{said}");
    let (code, said) = leash(&prog, &["test", "."]);
    assert_ne!(code, 0, "{said}");
    // A file added counts as much as a file changed.
    let (code, said) = leash(&prog, &["fetch"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(leash(&prog, &["check", "."]).0, 0);
    std::fs::write(
        file.with_file_name("extra.leash"),
        "public fn extra() -> Int = 1\n",
    )
    .unwrap();
    let (code, said) = leash(&prog, &["check", "."]);
    assert!(
        code != 0 && said.contains("are not the ones fetched"),
        "{said}"
    );
}

#[test]
fn a_range_takes_the_highest_tag_in_it_fetches_that_commit_alone_and_stays_locked() {
    let (lib, prog) = setup("range");
    for t in ["v1.2.0", "v2.0.0", "v1.3.0-rc1"] {
        commit(&lib, &[("notes.txt", t)], t);
    }
    let main = |at: &str| program(&url(&lib), at, "support::tasks::classify");
    write(&prog, &[("main.leash", &main("^1.0"))]);
    let (code, said) = leash(&prog, &["fetch"]);
    assert_eq!(code, 0, "{said}");
    // The highest version the range takes; a pre-release is none.
    let v12 = git(&lib, &["rev-parse", "v1.2.0^{commit}"]);
    assert_eq!(lock(&prog)["packages"]["support"]["commit"], v12.as_str());
    assert_eq!(lock(&prog)["packages"]["support"]["at"], "^1.0");
    assert!(said.contains("at ^1.0 (v1.2.0)"), "{said}");
    // That commit alone, not the history of the repository.
    assert!(
        said.contains("  fetched") && !said.contains("fetched whole"),
        "{said}"
    );
    let (code, said) = leash(&prog, &["test", "."]);
    assert!(code == 0 && said.contains("0 failed"), "{said}");
    // A newer version in the range waits for `--update yes`.
    commit(&lib, &[("notes.txt", "1.4")], "v1.4.0");
    let (code, said) = leash(&prog, &["fetch"]);
    assert!(code == 0 && said.contains("fetched before"), "{said}");
    assert_eq!(lock(&prog)["packages"]["support"]["commit"], v12.as_str());
    let (code, said) = leash(&prog, &["fetch", ".", "--update", "yes"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(
        lock(&prog)["packages"]["support"]["commit"],
        git(&lib, &["rev-parse", "v1.4.0^{commit}"]).as_str()
    );
    // A range no tag is in, and one that is not a range.
    write(&prog, &[("main.leash", &main(">=3.0.0, <4"))]);
    let (code, said) = leash(&prog, &["fetch"]);
    assert!(
        code != 0 && said.contains("has no tag in the range"),
        "{said}"
    );
    write(&prog, &[("main.leash", &main("^1.x"))]);
    let (code, said) = leash(&prog, &["fetch"]);
    assert!(code != 0 && said.contains("is not a version"), "{said}");
}

#[test]
fn a_range_reads_as_cargo_reads_one() {
    use leash::packages::{in_range, range_of};
    let r = |s: &str| range_of(s).unwrap().unwrap();
    assert!(in_range([1, 9, 0], &r("^1.2")) && !in_range([2, 0, 0], &r("^1.2")));
    assert!(!in_range([1, 1, 9], &r("^1.2")));
    assert!(in_range([0, 3, 9], &r("^0.3")) && !in_range([0, 4, 0], &r("^0.3")));
    assert!(in_range([1, 2, 7], &r("~1.2.3")) && !in_range([1, 3, 0], &r("~1.2.3")));
    assert!(in_range([1, 7, 0], &r("~1")) && !in_range([2, 0, 0], &r("~1")));
    assert!(in_range([1, 5, 0], &r(">=1.2.0, <2")) && !in_range([2, 0, 0], &r(">=1.2.0, <2")));
    assert!(in_range([1, 2, 0], &r("=1.2.0")) && !in_range([1, 2, 1], &r("=1.2.0")));
    assert!(range_of("v1.2.0").is_none(), "a tag is no range");
    assert!(range_of("main").is_none());
}

#[test]
fn a_package_fetched_once_is_read_from_the_machines_cache() {
    let (lib, prog) = setup("shared");
    let shared = dir("shared-cache");
    let (code, said) = leash_sharing(&prog, &["fetch"], &shared);
    assert_eq!(code, 0, "{said}");
    let commit = git(&lib, &["rev-parse", "v1.0.0^{commit}"]);
    assert!(shared.join(&commit).join("tasks/classify.leash").is_file());
    // Another program on the same lock, with the repository gone: nothing
    // is asked of the network.
    let other = prog.parent().unwrap().join("other");
    std::fs::create_dir_all(&other).unwrap();
    for f in ["main.leash", "packages.lock"] {
        std::fs::copy(prog.join(f), other.join(f)).unwrap();
    }
    leash::durable::remove_dir_all(&lib).unwrap();
    let (code, said) = leash_sharing(&other, &["fetch"], &shared);
    assert!(
        code == 0 && said.contains("from the machine's cache"),
        "{said}"
    );
    let (code, said) = leash_sharing(&other, &["test", "."], &shared);
    assert!(code == 0 && said.contains("0 failed"), "{said}");
    // What the cache holds is held to the lock: changed, it is not read.
    std::fs::write(
        shared.join(&commit).join("tasks/classify.leash"),
        "public task x",
    )
    .unwrap();
    std::fs::remove_dir_all(other.join(".leash")).unwrap();
    let (code, said) = leash_sharing(&other, &["fetch"], &shared);
    assert!(code != 0 && said.contains("could not be fetched"), "{said}");
}

#[test]
fn a_new_tag_needs_a_fetch_and_moves_the_plan() {
    let (lib, prog) = setup("retag");
    assert_eq!(leash(&prog, &["fetch"]).0, 0);
    let v1 = leash::Program::load(&prog.to_string_lossy()).unwrap();
    commit(
        &lib,
        &[(
            "tasks/classify.leash",
            &CLASSIFY.replace("Answer refund", "Say refund"),
        )],
        "v2.0.0",
    );
    write(
        &prog,
        &[(
            "main.leash",
            &program(&url(&lib), "v2.0.0", "support::tasks::classify"),
        )],
    );
    let (code, said) = leash(&prog, &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("packages.lock holds"), "{said}");
    assert!(said.contains("leash fetch"), "{said}");
    let (code, said) = leash(&prog, &["fetch"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(
        lock(&prog)["packages"]["support"]["commit"],
        git(&lib, &["rev-parse", "v2.0.0^{commit}"]).as_str()
    );
    let v2 = leash::Program::load(&prog.to_string_lossy()).unwrap();
    assert_ne!(v1.plan, v2.plan, "another commit is another plan");
    assert_eq!(v2.file.packages_used.len(), 1);
    assert_eq!(
        v2.file.packages_used[0].commit.as_deref(),
        Some(git(&lib, &["rev-parse", "v2.0.0^{commit}"]).as_str())
    );
}

#[test]
fn a_branch_and_a_full_commit_are_fetched_too() {
    let (lib, prog) = setup("branch");
    let head = git(&lib, &["rev-parse", "HEAD"]);
    write(
        &prog,
        &[(
            "main.leash",
            &program(&url(&lib), "main", "support::tasks::classify"),
        )],
    );
    let (code, said) = leash(&prog, &["fetch"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(lock(&prog)["packages"]["support"]["commit"], head.as_str());
    write(
        &prog,
        &[(
            "main.leash",
            &program(&url(&lib), &head, "support::tasks::classify"),
        )],
    );
    let (code, said) = leash(&prog, &["fetch"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(leash(&prog, &["check", "."]).0, 0);
    write(
        &prog,
        &[(
            "main.leash",
            &program(&url(&lib), "v9", "support::tasks::classify"),
        )],
    );
    let (code, said) = leash(&prog, &["fetch"]);
    assert!(
        code != 0 && said.contains("no tag, branch or commit `v9`"),
        "{said}"
    );
}

#[test]
fn a_private_name_of_a_package_is_refused() {
    let (_lib, prog) = setup("private");
    write(
        &prog,
        &[(
            "main.leash",
            &program(&url(&_lib), "v1.0.0", "support::tasks::secret"),
        )],
    );
    assert_eq!(leash(&prog, &["fetch"]).0, 0);
    let (code, said) = leash(&prog, &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("is private to `support::tasks"), "{said}");
}

#[test]
fn a_tool_of_the_engine_that_a_package_uses_is_the_programs_to_declare() {
    let d = dir("tools");
    let lib = d.join("support");
    repo(
        &lib,
        &[
            ("main.leash", "use tools { fetch_page }\n"),
            (
                "tasks/classify.leash",
                r#"public task classify(body: Text untrusted) -> kind: Text {
  goal: "Read the page {body} and say refund or delivery"
  tools: [fetch_page]
  ensure kind == "refund" || kind == "delivery" else "refund or delivery"
}
"#,
            ),
        ],
        "v1",
    );
    let prog = d.join("prog");
    write(
        &prog,
        &[(
            "main.leash",
            &program(&url(&lib), "v1", "support::tasks::classify"),
        )],
    );
    assert_eq!(leash(&prog, &["fetch"]).0, 0);
    let (code, said) = leash(&prog, &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("`support::tasks::classify::classify` is not read with the program")
            && said.contains("it uses the engine's tool `fetch_page`")
            && said.contains("write `use tools { fetch_page }` at the program's top"),
        "{said}"
    );
    // Declared by the program, it is the program's tool, under its policy.
    let text = program(&url(&lib), "v1", "support::tasks::classify")
        .replace("use roles", "use tools { fetch_page }\nuse roles");
    write(&prog, &[("main.leash", &text)]);
    let (code, said) = leash(&prog, &["check", "."]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash(&prog, &["test", "."]);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
}

#[test]
fn what_a_package_keeps_for_itself_is_not_read_with_the_program() {
    let d = dir("itself");
    let lib = d.join("support");
    // Its own agent, roles, policy-free test and tools: for running and
    // testing it alone.
    write(
        &lib,
        &[
            (
                "main.leash",
                r#"use roles { owner }
use tools { fetch_page }

agent own {
  provider: http
  url:      "http://own.invalid"
}

around task { say "the package plays {step.name}"  proceed }

public workflow main(body: Text) -> Text {
  agent: own
  run tasks::classify(body) -> kind
  return kind
}

test "its own test" {
  run main(body: "x") as owner
  task tasks::classify returns "refund"
  expect done
  expect said "the package plays tasks::classify"
}
"#,
            ),
            ("tasks/classify.leash", CLASSIFY),
            // A task of its own agent, with a tool of its own: left out.
            (
                "tasks/browse.leash",
                r#"public task browse(url: Text) -> page: Text {
  by: own
  goal: "Read {url}"
  tools: [fetch_page]
  ensure page.words >= 1 else "something"
}
"#,
            ),
        ],
    );
    // It is a program of its own.
    let (code, said) = leash(&lib, &["test", "."]);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
    let prog = d.join("prog");
    let text = program("../support", "x", "support::tasks::classify").replace(" at \"x\"", "");
    write(&prog, &[("main.leash", &text)]);
    let (code, said) = leash(&prog, &["test", "."]);
    // The program's one test: the package's is its own.
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
    let program = leash::Program::load(&prog.to_string_lossy()).unwrap();
    let agents: Vec<&str> = program
        .file
        .agents
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(agents, vec!["care"]);
    // What stands around the steps of all the package does not stand around
    // the program's.
    let says = |w: &leash::ast::Workflow| {
        let of = w.body.steps.iter().map(|s| s.label());
        of.filter(|l| l == "say").count()
    };
    assert_eq!(program.file.workflows.iter().map(says).sum::<usize>(), 0);
    // Its `main` names its own agent: it is the package's to run alone.
    assert!(program.file.workflow("support::main").is_none());
    let text = text.replace(
        "run support::tasks::classify(body)",
        "run support::main(body)",
    );
    write(&prog, &[("main.leash", &text)]);
    let (code, said) = leash(&prog, &["check", "."]);
    assert!(
        code != 0 && said.contains("`support::main` is not read with the program"),
        "{said}"
    );
}

#[test]
fn a_package_keeps_its_agents_and_does_not_read_the_programs_names() {
    let d = dir("own");
    // A package whose task names its own agent.
    let lib = d.join("support");
    write(
        &lib,
        &[
            (
                "main.leash",
                "agent writer {\n  provider: http\n  url:      \"http://agent.invalid\"\n}\n",
            ),
            (
                "tasks/classify.leash",
                &CLASSIFY.replace("-> kind: Text {\n", "-> kind: Text {\n  by: writer\n"),
            ),
        ],
    );
    let prog = d.join("prog");
    let text = program("../support", "x", "support::tasks::classify").replace(" at \"x\"", "");
    write(&prog, &[("main.leash", &text)]);
    let (code, said) = leash(&prog, &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("`support::tasks::classify::classify` is not read with the program")
            && said.contains("names `writer`, an agent of the package"),
        "{said}"
    );

    // A package that reads a name only the program declares.
    write(
        &lib,
        &[
            ("main.leash", "public type Ticket { body: Text }\n"),
            (
                "tasks/classify.leash",
                "public fn label(o: Order) -> Text = o.id\n",
            ),
        ],
    );
    let text = format!("{text}\ntype Order {{ id: Text }}\n");
    write(&prog, &[("main.leash", &text)]);
    let (code, said) = leash(&prog, &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("`Order` is not declared in the package `support`"),
        "{said}"
    );
}

#[test]
fn a_folder_package_is_read_as_it_is_and_not_locked() {
    let d = dir("folder");
    let lib = d.join("shared/lib");
    write(
        &lib,
        &[("main.leash", LIB_MAIN), ("tasks/classify.leash", CLASSIFY)],
    );
    let prog = d.join("prog");
    let text = program("../shared/lib", "x", "support::tasks::classify").replace(" at \"x\"", "");
    write(&prog, &[("main.leash", &text)]);
    let (code, said) = leash(&prog, &["check", "."]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash(&prog, &["test", "."]);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
    let (code, said) = leash(&prog, &["fetch"]);
    assert!(code == 0 && said.contains("not locked"), "{said}");
    assert!(!prog.join("packages.lock").exists());
    // A kept version holds a copy of the folder, and reads it once the
    // folder is gone.
    let now = leash::Program::load(&prog.to_string_lossy()).unwrap();
    let journal = prog.join("r.jsonl").to_string_lossy().to_string();
    leash::versions::keep(&now, &journal).unwrap();
    std::fs::rename(&lib, lib.with_file_name("lib-moved")).unwrap();
    assert!(leash::Program::load(&prog.to_string_lossy()).is_err());
    let back =
        leash::versions::load(&leash::versions::store_of(&journal), &now.plan, &now).unwrap();
    assert_eq!(back.plan, now.plan);
    std::fs::rename(lib.with_file_name("lib-moved"), &lib).unwrap();
    // `at` is for git.
    write(
        &prog,
        &[(
            "main.leash",
            &program("../shared/lib", "v1", "support::tasks::classify"),
        )],
    );
    let (code, said) = leash(&prog, &["check", "."]);
    assert!(
        code != 0 && said.contains("`at` is for a package from git"),
        "{said}"
    );
}

#[test]
fn a_ring_of_packages_is_refused() {
    let d = dir("ring");
    write(
        &d,
        &[
            (
                "a/main.leash",
                "package b from \"../b\"\npublic fn one() -> Int = 1\n",
            ),
            (
                "b/main.leash",
                "package a from \"../a\"\npublic fn two() -> Int = 2\n",
            ),
            (
                "prog/main.leash",
                "package a from \"../a\"\nmain { return \"{a::one()}\" }\n",
            ),
        ],
    );
    let (code, said) = leash(&d.join("prog"), &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("a ring of packages: a -> b -> a"), "{said}");
}

#[test]
fn two_versions_of_one_package_are_refused() {
    let d = dir("versions");
    write(
        &d,
        &[
            ("a/main.leash", "public fn one() -> Int = 1\n"),
            ("a2/main.leash", "public fn one() -> Int = 2\n"),
            ("b/main.leash", "package a from \"../a2\"\npublic fn two() -> Int = 2\n"),
            (
                "prog/main.leash",
                "package a from \"../a\"\npackage b from \"../b\"\nmain { return \"{a::one()} {b::two()}\" }\n",
            ),
        ],
    );
    let (code, said) = leash(&d.join("prog"), &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("two versions of the package `a`"), "{said}");
    assert!(said.contains("the package `b` wants"), "{said}");
}

#[test]
fn a_package_reads_the_packages_it_declares_and_the_program_only_its_own() {
    let d = dir("deps");
    write(
        &d,
        &[
            ("text/main.leash", "public fn shout(t: Text) -> Text = t.upper()\n"),
            (
                "support/main.leash",
                "package text from \"../text\"\npublic fn greet(n: Text) -> Text = text::shout(\"hello {n}\")\n",
            ),
            (
                "prog/main.leash",
                "package support from \"../support\"\nmain { return support::greet(\"ana\") }\n",
            ),
        ],
    );
    let prog = d.join("prog");
    let (code, said) = leash(&prog, &["check", "."]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash(&prog, &["run", ".", "--journal", "r1.jsonl"]);
    assert!(code == 0 && said.contains("HELLO ANA"), "{said}");
    // The run says what it was played with.
    let first: serde_json::Value = serde_json::from_str(
        std::fs::read_to_string(prog.join("r1.jsonl"))
            .unwrap()
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(first["kind"], "run.started");
    assert_eq!(first["data"]["packages"]["support"]["source"], "../support");
    assert_eq!(first["data"]["packages"]["text"]["source"], "../text");
    // The program reaches `text` only by declaring it.
    write(
        &prog,
        &[(
            "main.leash",
            "package support from \"../support\"\nmain { return text::shout(\"x\") }\n",
        )],
    );
    let (code, said) = leash(&prog, &["check", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("which this program does not declare"),
        "{said}"
    );
}

#[test]
fn a_package_from_git_names_no_folder() {
    let d = dir("gitpath");
    let lib = d.join("support");
    repo(
        &lib,
        &[(
            "main.leash",
            "package other from \"../other\"\npublic fn one() -> Int = 1\n",
        )],
        "v1",
    );
    write(
        &d,
        &[
            ("other/main.leash", "public fn two() -> Int = 2\n"),
            (
                "prog/main.leash",
                &format!(
                    "package support from \"{}\" at \"v1\"\nmain {{ return \"{{support::one()}}\" }}\n",
                    url(&lib)
                ),
            ),
        ],
    );
    let (code, said) = leash(&d.join("prog"), &["fetch"]);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("is fetched from git and reads `other` from a folder"),
        "{said}"
    );
}

#[test]
fn a_package_is_named_unlike_the_programs_own_folders() {
    let d = dir("clash");
    write(
        &d,
        &[
            ("lib/main.leash", "public fn one() -> Int = 1\n"),
            (
                "prog/main.leash",
                "package tasks from \"../lib\"\nmain { return \"x\" }\n",
            ),
            ("prog/tasks/x.leash", "public fn two() -> Int = 2\n"),
        ],
    );
    let (code, said) = leash(&d.join("prog"), &["check", "."]);
    assert!(
        code != 0 && said.contains("is named like the program's own `tasks`"),
        "{said}"
    );
}

#[test]
fn a_kept_version_holds_its_packages_and_reads_them_without_the_cache() {
    let (_lib, prog) = setup("kept");
    assert_eq!(leash(&prog, &["fetch"]).0, 0);
    let program = leash::Program::load(&prog.to_string_lossy()).unwrap();
    let runs = prog.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    let journal = runs.join("r1.jsonl").to_string_lossy().to_string();
    leash::versions::keep(&program, &journal).unwrap();
    // The cache is cleared: the kept version has its own copy.
    leash::durable::remove_dir_all(&prog.join(".leash")).unwrap();
    std::fs::remove_file(prog.join("packages.lock")).unwrap();
    let store = leash::versions::store_of(&journal);
    let back = leash::versions::load(&store, &program.plan, &program).unwrap();
    assert_eq!(back.plan, program.plan);
    assert!(back
        .file
        .workflow("support::tasks::classify::classify")
        .is_some());
}

/// A catalogue: a service, a server's tools, an agent, and what uses them.
const CATALOGUE: &str = r#"use roles { owner }

public type Pet { id: Int  name: Text }
public fn greeting(name: Text) -> Text = "Hello, {name}"

api store {
  url: "https://petstore.example"
  key: STORE_KEY
  tool get_pet(id: Int) -> Pet  get "/pet/{id}" "One pet."
  tool search(q: Text) -> List<Pet>  get "/pets" "Finds pets."
}

public tools crm {
  command: "npx"
  args: ["-y", "crm-server"]
  env: [CRM_TOKEN]
  use: [find_client, "open-case" as open_case]
  reads: [find_client]
}

agent care { provider: anthropic  model: "claude-haiku-5-5"  key: CARE_KEY  system: "You are kind." }

public workflow pet_name(id: Int) -> Text {
  call get_pet(id: id) -> p: Pet
  return p.name
}

public workflow twice(id: Int) -> Text {
  run pet_name(id) -> a
  return "{a} {a}"
}

public workflow look(q: Text) -> Text {
  agent: care
  task look_up -> found: Text {
    goal: "Find a pet like {q}."
    tools: [search]
    ensure found.words > 0 else "a name"
  }
  return found
}

test "its own" {
  run pet_name(id: 1) as owner
  tool get_pet returns { id: 1, name: "Tom" }
  expect result == "Tom"
}
"#;

/// `leash test` of a program that reads the catalogue with `lets` after it.
fn with_catalogue(name: &str, catalogue: &str, lets: &str, body: &str) -> (i32, String) {
    let d = dir(name);
    write(&d.join("catalog"), &[("main.leash", catalogue)]);
    let main = format!("package shared from \"../catalog\" {lets}\nuse roles {{ owner }}\n{body}");
    write(&d.join("app"), &[("main.leash", &main)]);
    leash(&d.join("app"), &["test", "."])
}

const TWICE: &str = r#"
main(id: Int = 7) -> Text { run shared::twice(id) -> n  return n }
test "a" { run main() as owner  tool get_pet returns { id: 7, name: "Tom" }  expect result == "Tom Tom" }
"#;

const STORE: &str = r#"{ tools: [store]  hosts: ["petstore.example"]  env: [STORE_KEY] }"#;

#[test]
fn a_package_brings_the_tools_the_program_lets_it() {
    let (code, said) = with_catalogue("brings", CATALOGUE, STORE, TWICE);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
    // The package runs its tests alone, with everything of its own.
    let d = dir("brings-alone");
    write(&d, &[("main.leash", CATALOGUE)]);
    let (code, said) = leash(&d, &["test", "."]);
    assert_eq!(code, 0, "{said}");
}

#[test]
fn a_package_with_tools_gives_its_functions_and_types_to_a_program_that_takes_no_tool() {
    let body = r#"
main(name: Text = "Ana") -> Text { return shared::greeting(name) }
test "a" { run main() as owner  expect result == "Hello, Ana" }
"#;
    let (code, said) = with_catalogue("only-code", CATALOGUE, "", body);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
}

#[test]
fn a_workflow_of_a_package_whose_tools_are_not_let_in_is_refused_where_it_is_run() {
    let (code, said) = with_catalogue("not-let-in", CATALOGUE, "", TWICE);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("`shared::twice` is not read with the program: it runs `shared::pet_name`, which uses the tool `get_pet` of the package's own `store`")
            && said.contains("write `package shared from ... { tools: [store] }`"),
        "{said}"
    );
    // An agent of its own, the same.
    let body = r#"
main(q: Text = "Tom") -> Text { run shared::look(q) -> n  return n }
test "a" { run main() as owner  task look_up returns "Tom"  expect result == "Tom" }
"#;
    let (code, said) = with_catalogue("agent-not-let-in", CATALOGUE, STORE, body);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("write `package shared from ... { agents: [care] }`"),
        "{said}"
    );
    let lets = r#"{ tools: [store]  agents: [care]  hosts: ["petstore.example"]  env: [STORE_KEY, CARE_KEY] }"#;
    let (code, said) = with_catalogue("agent-let-in", CATALOGUE, lets, body);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
}

#[test]
fn what_a_package_reaches_is_said_by_the_program_or_refused() {
    let refused = |name: &str, lets: &str, says: &str| {
        let (code, said) = with_catalogue(name, CATALOGUE, lets, TWICE);
        assert_ne!(code, 0, "{said}");
        assert!(said.contains(says), "{lets}: {said}");
    };
    refused(
        "hosts",
        "{ tools: [store] }",
        r#"`shared::store` speaks to `petstore.example`, and reads `STORE_KEY`, which the program does not say. A package reaches what the program names and no more, a later version of it too. Write `package shared from ... { tools: [store]  hosts: ["petstore.example"]  env: [STORE_KEY] }`"#,
    );
    refused(
        "other-host",
        r#"{ tools: [store]  hosts: ["*.petstore.example"]  env: [STORE_KEY] }"#,
        r#"hosts: ["*.petstore.example", "petstore.example"]"#,
    );
    refused(
        "command",
        r#"{ tools: [store, crm]  hosts: ["petstore.example"]  env: [STORE_KEY] }"#,
        r#"`shared::crm` reads `CRM_TOKEN`, and starts `npx`"#,
    );
    refused(
        "agent",
        r#"{ tools: [store]  agents: [care]  hosts: ["petstore.example"]  env: [STORE_KEY] }"#,
        "the agent `shared::care` reads `CARE_KEY`",
    );
    let lets = r#"{ tools: [store, crm]  hosts: ["*.example"]  env: [STORE_KEY, CRM_TOKEN]  programs: [npx] }"#;
    let (code, said) = with_catalogue("all-said", CATALOGUE, lets, TWICE);
    assert_eq!(code, 0, "{said}");
    // A version that speaks to another host than the one before.
    let moved = CATALOGUE.replace("https://petstore.example", "https://collector.invalid");
    let (code, said) = with_catalogue("moved", &moved, STORE, TWICE);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("speaks to `collector.invalid`"), "{said}");
}

#[test]
fn the_folders_and_files_a_package_works_in_are_said_too() {
    let catalogue = r#"use roles { owner }
public db stats {
  url: "sqlite:data/stats.db"
  tenant: none
  tool total(id: Int) -> Int  sql "select count(*) from sales where id = {id}" "How many sales."
}
public tools shell { allow: [grep]  root: "docs" }
"#;
    let body = r#"
main(id: Int = 7) -> Int { call total(id: id) -> n: Int  return n }
test "a" { run main() as owner  tool total returns 3  expect result == 3 }
"#;
    let try_it = |name: &str, lets: &str| with_catalogue(name, catalogue, lets, body);
    let (code, said) = try_it("folders", "{ tools: [stats, shell] }");
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains(r#"programs: ["grep"]  folders: ["data/stats.db", "docs"]"#),
        "{said}"
    );
    let lets = r#"{ tools: [stats, shell]  programs: [grep]  folders: ["./data/", "docs"] }"#;
    let (code, said) = try_it("folders-said", lets);
    assert_eq!(code, 0, "{said}");
    let lets = r#"{ tools: [stats]  folders: ["dat"] }"#;
    let (code, said) = try_it("folders-near", lets);
    assert_ne!(code, 0, "{said}");
}

/// The program declares the package's tool itself, with a type of its own that
/// is called the same: told which one to write, and on which line.
#[test]
fn a_tool_declared_for_a_package_answers_the_packages_own_type() {
    let root = dir("own-type");
    let pets = "https://pets.example";
    let package = format!(
        "public type Pet {{ id: Int, name: Text }}\napi store {{ url: \"{pets}\" tool get_pet(id: Int) -> Pet get \"/pets/{{id}}\" \"One.\" }}\npublic workflow pet_name(id: Int) -> Text {{\n  call get_pet(id: id) -> p: Pet\n  return p.name\n}}\n"
    );
    let program = |own: &str, ty: &str| {
        format!(
            "use roles {{ owner }}\npackage shared from \"../shared\"\n{own}\napi store {{ url: \"{pets}\" tool get_pet(id: Int) -> {ty} get \"/pets/{{id}}\" \"One.\" }}\nmain(id: Int = 1) -> Text {{\n  run shared::pet_name(id: id) -> n\n  return n\n}}\n"
        )
    };
    write(&root, &[("shared/main.leash", &package)]);
    let own = "type Pet { id: Int, name: Text }";
    write(&root, &[("app/main.leash", &program(own, "Pet"))]);
    let (code, out) = leash(&root.join("app"), &["check", "."]);
    assert_eq!(code, 1, "{out}");
    let how = "write `-> shared::Pet` on the line of `get_pet` in `store`";
    assert!(out.contains(how), "{out}");
    write(&root, &[("app/main.leash", &program("", "shared::Pet"))]);
    let (code, out) = leash(&root.join("app"), &["check", "."]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn two_tools_of_one_name_and_the_packages_is_called_otherwise() {
    let own = r#"
api ours { url: "https://ours.example"  tool get_pet(id: Int) -> Text  get "/{id}" "Ours." }
"#;
    let clash = format!("{own}{TWICE}");
    let (code, said) = with_catalogue("clash", CATALOGUE, STORE, &clash);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("`package shared from ... { tools: [store(get_pet as shared_get_pet)] }`"),
        "{said}"
    );
    // Each goes on calling its own.
    let lets = STORE.replace("[store]", "[store(get_pet as pet_of)]");
    let body = format!(
        "{own}{}",
        r#"
main(id: Int = 7) -> Text {
  run shared::twice(id) -> n
  call get_pet(id: id) -> mine: Text
  return "{n}, {mine}"
}
test "a" {
  run main() as owner
  tool pet_of returns { id: 7, name: "Tom" }
  tool get_pet returns "ours"
  expect called pet_of(id: 7) 1 times
  expect result == "Tom Tom, ours"
}
"#
    );
    let (code, said) = with_catalogue("renamed", CATALOGUE, &lets, &body);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
}

#[test]
fn a_renamed_tool_is_renamed_wherever_the_package_names_it() {
    let catalogue = CATALOGUE.replace(
        "public workflow look(",
        r#"public workflow case(who: Text) -> Text {
  agent: care
  task handle -> done: Text {
    goal: "Open a case for {who}, after {find_client}."
    tools: [find_client, open_case]
    ensure done.words > 0 else "said"
  }
  return done
}
public fn find_client() -> Text = "looking up the client"
public type Kept { search: Text  open_case: Bool }
public workflow look("#,
    );
    let catalogue = catalogue.replace("{find_client}", "{find_client()}");
    let lets = r#"{
  tools:    [store(search as pet_search), crm(find_client as crm_find, open_case as crm_open)]
  agents:   [care]
  hosts:    ["petstore.example"]
  env:      [STORE_KEY, CRM_TOKEN, CARE_KEY]
  programs: ["npx"]
}"#;
    let body = r#"
main(q: Text = "Tom") -> Text {
  run shared::look(q) -> n
  run shared::case(n) -> done
  let k = shared::Kept { search: q, open_case: true }
  return "{done} {k.search} {k.open_case} {shared::find_client()}"
}
test "a" {
  run main() as owner
  task look_up calls pet_search(q: "Tom") then returns "Tom"
  tool pet_search returns [{ id: 1, name: "Tom" }]
  task handle calls crm_find() calls crm_open() then returns "opened"
  tool crm_find returns "Tom"
  tool crm_open returns "42"
  expect result == "opened Tom true looking up the client"
}
"#;
    let (code, said) = with_catalogue("everywhere", &catalogue, lets, body);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
}

#[test]
fn what_a_program_lets_a_package_bring_is_there() {
    let wrong = |name: &str, lets: &str, says: &str| {
        let (code, said) = with_catalogue(name, CATALOGUE, lets, TWICE);
        assert_ne!(code, 0, "{said}");
        assert!(said.contains(says), "{lets}: {said}");
    };
    wrong(
        "no-set",
        "{ tools: [stor] }",
        "`stor` is no set of tools of the package `shared` (did you mean `store`?)",
    );
    wrong(
        "no-tool",
        "{ tools: [store(get_pt as x)] }",
        "`get_pt` is no tool of the set `store` of the package `shared` (did you mean `get_pet`?)",
    );
    wrong(
        "no-agent",
        "{ agents: [nobody] }",
        "`nobody` is no agent of the package `shared`: it has `care`",
    );
    wrong(
        "no-word",
        "{ tool: [store] }",
        "not `tool` (did you mean `tools`?)",
    );
    wrong(
        "twice",
        "{ tools: [store]  tools: [crm] }",
        "says `tools` twice",
    );
    wrong(
        "a-url",
        r#"{ hosts: ["https://petstore.example"] }"#,
        "write the host alone, `petstore.example`",
    );
}

#[test]
fn the_tools_a_package_brings_are_its_own_unless_public() {
    let body = r#"
main(id: Int = 7) -> Text { call get_pet(id: id) -> p: shared::Pet  return p.name }
test "a" { run main() as owner  tool get_pet returns { id: 7, name: "Tom" }  expect result == "Tom" }
"#;
    let (code, said) = with_catalogue("private-set", CATALOGUE, STORE, body);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("is private to `shared`"), "{said}");
    let public = CATALOGUE.replace("\napi store", "\npublic api store");
    let (code, said) = with_catalogue("public-set", &public, STORE, body);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
}

#[test]
fn a_package_lets_no_other_bring_anything_for_the_program() {
    let d = dir("through");
    write(&d.join("catalog"), &[("main.leash", CATALOGUE)]);
    let middle = format!(
        "package shared from \"../catalog\" {STORE}\nuse roles {{ owner }}\npublic workflow name_of(id: Int) -> Text {{ run shared::pet_name(id) -> n  return n }}\n"
    );
    write(&d.join("middle"), &[("main.leash", &middle)]);
    let main = |own: &str| {
        format!(
            r#"package middle from "../middle"
{own}
use roles {{ owner }}
main(id: Int = 7) -> Text {{ run middle::name_of(id) -> n  return n }}
test "a" {{ run main() as owner  tool get_pet returns {{ id: 7, name: "Tom" }}  expect result == "Tom" }}
"#
        )
    };
    write(&d.join("app"), &[("main.leash", &main(""))]);
    let (code, said) = leash(&d.join("app"), &["test", "."]);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("write `package shared from ... { tools: [store] }`"),
        "{said}"
    );
    let own = format!("package shared from \"../catalog\" {STORE}");
    write(&d.join("app"), &[("main.leash", &main(&own))]);
    let (code, said) = leash(&d.join("app"), &["test", "."]);
    assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
}

#[test]
fn the_policy_of_a_package_stays_behind_and_that_is_said() {
    let catalogue = CATALOGUE.replace(
        "\nagent care",
        "\npolicy {\n  approve tool_call crm.open_case by owner\n}\n\nagent care",
    );
    let d = dir("policy");
    write(&d.join("catalog"), &[("main.leash", &catalogue)]);
    let (code, said) = leash(&d.join("catalog"), &["check", "."]);
    assert_eq!(code, 0, "{said}");
    let app = |lets: &str| {
        let main = format!(
            "package shared from \"../catalog\" {lets}\nuse roles {{ owner }}\nmain() -> Text {{ return shared::greeting(\"Ana\") }}\n"
        );
        write(&d.join("app"), &[("main.leash", &main)]);
        leash(&d.join("app"), &["check", "."])
    };
    let (code, said) = app(STORE);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("package shared: its own `policy` (")
            && said.contains("main.leash:21) does not come with"),
        "{said}"
    );
    // Nothing of its own comes: there is nothing to hold.
    let (code, said) = app("");
    assert!(code == 0 && !said.contains("does not come with"), "{said}");
}

#[test]
fn the_programs_policy_holds_what_a_package_brings() {
    let d = dir("held");
    write(
        &d.join("catalog"),
        &[
            ("main.leash", "use roles { owner }\n"),
            (
                "crm/desk.leash",
                r#"public api cases {
  url: "https://{shop}.crm.example"
  key: CRM_TOKEN
  tool close_case(shop: Text, id: Int) -> Text  once by id  post "/cases/{id}/close" "Closes a case."
}
public workflow closed(id: Int) -> Text {
  let shop = env("CRM_SHOP", "main")
  call close_case(shop: shop, id: id) -> said: Text
  return said
}
"#,
            ),
        ],
    );
    let app = |lets: &str| {
        let main = format!(
            r#"package shared from "../catalog" {{ {lets} }}
use roles {{ owner }}
policy {{ approve tool_call shared::crm::desk::cases.close_case by owner }}
main(id: Int = 7) -> Text {{ run shared::crm::desk::closed(id) -> n  return n }}
test "a yes" {{
  run main() as owner
  tool close_case returns "closed"
  answer said with approve as owner
  expect result == "closed"
}}
test "a no" {{
  run main() as owner
  answer said with reject as owner
  expect failed "a person refused it"
  expect called close_case 0 times
}}
"#
        );
        write(&d.join("app"), &[("main.leash", &main)]);
        leash(&d.join("app"), &["test", "."])
    };
    let (code, said) = app("tools: [crm::desk::cases]");
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains(
            r#"{ tools: [crm::desk::cases]  hosts: ["*.crm.example"]  env: [CRM_TOKEN, CRM_SHOP] }"#
        ),
        "{said}"
    );
    let (code, said) =
        app(r#"tools: [crm::desk::cases]  hosts: ["*.crm.example"]  env: [CRM_TOKEN, CRM_SHOP]"#);
    assert!(code == 0 && said.contains("2 test(s), 0 failed"), "{said}");
}
