//! `tools box { image: "python:3"  allow: [python3, sh] }`: programs that run
//! in a container. The program that runs containers is a stand-in here
//! (`stand_in/containers.py`): what is held is what it is asked, and what the
//! engine makes of its answers.

use leash::Program;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

fn program(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    let errs = match Program::parse(src) {
        Ok(_) => panic!("accepted, and `{why}` was expected"),
        Err(e) => e.join("\n"),
    };
    assert!(errs.contains(why), "{errs}\n-- expected: {why}");
}

/// A program in a folder of its own, with what runs its containers.
struct Place(PathBuf);

impl Place {
    fn new(name: &str, src: &str) -> Place {
        let d = std::env::temp_dir()
            .join(format!("leash-contained-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("p")).unwrap();
        std::fs::write(d.join("p/main.leash"), src).unwrap();
        std::fs::create_dir_all(d.join("bin")).unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stand_in/containers.py");
        std::fs::copy(from, d.join("bin/docker")).unwrap();
        Place(leash::real::path(&d).unwrap())
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.args(args).current_dir(self.0.join("p"));
        c.env("LEASH_CONTAINERS", self.0.join("bin/docker"));
        c.env("SHOP_TOKEN", "s3cret-of-the-shop");
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }

    fn run(&self, more: &[&str]) -> Result<String, String> {
        let journal = self.0.join("run.jsonl");
        let journal = journal.to_str().unwrap();
        let mut args = vec!["run", ".", "--as", "owner", "--quiet", "yes"];
        args.extend(["--journal", journal]);
        args.extend(more);
        said(self.command(&args).output().unwrap())
    }

    /// What was asked of the program that runs containers, a line each.
    fn asked(&self) -> Vec<String> {
        let all = std::fs::read_to_string(self.0.join("bin/asked")).unwrap_or_default();
        let words = |l: &str| serde_json::from_str::<Vec<String>>(l).unwrap().join(" ");
        all.lines().map(words).collect()
    }

    fn asked_for(&self, begins: &str) -> Vec<String> {
        let mut all = self.asked();
        all.retain(|l| l.starts_with(begins));
        all
    }

    /// The containers there are.
    fn left(&self) -> Vec<String> {
        let all = std::fs::read_dir(self.0.join("bin/boxes"));
        let all = all.into_iter().flatten().flatten();
        let mut all: Vec<String> = all
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        all.sort();
        all
    }

    fn waits_for(&self, what: impl Fn(&Place) -> bool) {
        let began = Instant::now();
        while !what(self) {
            assert!(began.elapsed() < Duration::from_secs(30), "it never came");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn said(out: Output) -> Result<String, String> {
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    match out.status.success() {
        true => Ok(said),
        false => Err(said + &String::from_utf8_lossy(&out.stderr)),
    }
}

/// `python3`, which the stand-in is written in.
fn can() -> bool {
    let there = Command::new("python3").arg("--version").output().is_ok();
    if !there {
        eprintln!("skipped: no python3 here");
    }
    cfg!(unix) && there
}

const HEAD: &str = "use roles { owner }\n";

#[test]
fn a_program_runs_in_a_container_that_is_gone_after() {
    if !can() {
        return;
    }
    let p = Place::new(
        "gone",
        &format!(
            r#"{HEAD}
tools box {{
  image: "python:3"  allow: [sh, cat]  root: "work"
  volumes: {{ "refs": "/refs" read only }}
  env: {{ TOKEN: SHOP_TOKEN, PLACE: "attic" }}
  memory: 256 MB
  options: ["--cpus", "2"]
}}
main(t: Text) -> Text {{
  call cat(args: [], stdin: t) -> a: Text
  call sh(args: ["-c", "echo $TOKEN $PLACE $MORE; echo made > made.txt"], env: Map {{ "MORE": "one two" }}) -> b: Text
  call sh(args: ["-c", "echo out; echo err >&2; exit 3"]) -> r: ProcessReply
  return "{{a}}|{{b.trim}}|{{r.code}} {{r.output.trim}} {{r.errors.trim}}"
}}
"#
        ),
    );
    std::fs::create_dir_all(p.0.join("p/refs")).unwrap();
    let out = p.run(&["t=hello"]).unwrap();
    // (A key that the program prints is not written down, and is told.)
    assert!(out.starts_with("hello|"), "{out}");
    assert!(out.ends_with("attic one two|3 out err"), "{out}");
    let made = std::fs::read_to_string(p.0.join("p/work/made.txt")).unwrap();
    assert_eq!(made.trim(), "made");
    assert!(p.left().is_empty(), "{:?}", p.left());

    let ran = p.asked_for("run ");
    assert_eq!(ran.len(), 3, "{ran:#?}");
    let at = p.0.join("p").display().to_string();
    for part in [
        "--network none".to_string(),
        format!("--mount type=bind,source={at}/work,target=/work"),
        format!("--mount type=bind,source={at}/refs,target=/refs,readonly"),
        "--workdir /work".into(),
        "--memory 268435456".into(),
        "--cpus 2 --entrypoint sh python:3 -c".into(),
        "--env TOKEN --env PLACE --env MORE --env LEASH_CALL_KEY".into(),
    ] {
        assert!(ran[1].contains(&part), "{}\n-- without {part}", ran[1]);
    }
    // Its input is held open only where it is given one.
    assert!(ran[0].contains(" -i ") && !ran[1].contains(" -i "));
    // What a variable holds is in no argument, which others could read.
    let all = p.asked().join("\n");
    assert!(!all.contains("s3cret") && !all.contains("one two"), "{all}");
    let journal = std::fs::read_to_string(p.0.join("run.jsonl")).unwrap();
    assert!(!journal.contains("s3cret"), "{journal}");
}

#[test]
fn an_image_of_one_program_is_a_tool() {
    if !can() {
        return;
    }
    let p = Place::new(
        "itself",
        &format!(
            r#"{HEAD}
tools convert {{ image: TOOL_IMAGE }}
main(t: Text) -> Text {{
  call convert(args: ["-f", "html"], stdin: t) -> a: Text
  call convert(stdin: "x", name: "job-7") -> b: Text
  return "{{a.trim}}|{{b.trim}}"
}}
"#
        ),
    );
    let e = p.run(&["t=hello"]).unwrap_err();
    assert!(e.contains("TOOL_IMAGE"), "{e}");
    std::fs::write(p.0.join("p/.env"), "TOOL_IMAGE=tool:1\n").unwrap();
    let out = p.run(&["t=hello"]).unwrap();
    assert_eq!(out, "tool: -f html\nhello|tool: \nx");
    let ran = p.asked_for("run ");
    assert!(!ran[0].contains("--entrypoint"), "{}", ran[0]);
    assert!(ran[1].starts_with("run --name job-7 "), "{}", ran[1]);
}

#[test]
fn a_run_has_a_container_of_its_own() {
    if !can() {
        return;
    }
    let p = Place::new(
        "per-run",
        &format!(
            r#"{HEAD}
signal go: Text
tools box {{ image: "python:3"  allow: [sh]  container: per run }}
main() -> Text {{
  call sh(args: ["-c", "echo one > $DISK/a"])
  call sh(args: ["-c", "cat $DISK/a"]) -> a: Text
  wait for signal go timeout 1d -> g
  call sh(args: ["-c", "echo two >> $DISK/a; cat $DISK/a"]) -> b: Text
  return "{{a.trim}}|{{b.trim}}"
}}
"#
        ),
    );
    let waits = p.run(&[]).unwrap_err();
    assert!(waits.contains("waiting for signal go"), "{waits}");
    // It waits with the run, stopped.
    let left = p.left();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with("leash-") && left[0].ends_with("-box"));
    assert_eq!(p.asked_for("run ").len(), 1);
    assert_eq!(p.asked_for("exec ").len(), 2);
    assert_eq!(p.asked_for("stop -t 0 leash-").len(), 1);
    let runs = p.0.display().to_string();
    let args = [
        "emit", ".", "go", "--value", "\"x\"", "--as", "owner", "--runs",
    ];
    let args: Vec<&str> = args.iter().copied().chain([runs.as_str()]).collect();
    said(p.command(&args).output().unwrap()).unwrap();
    p.waits_for(|p| p.left().is_empty());
    let out = p.waits_until_done();
    assert_eq!(out, "one|one\ntwo");
    assert_eq!(p.asked_for("run ").len(), 1);
    let again = |b: &str| p.asked_for(b).len();
    assert_eq!(again("start leash-") + again("restart -t 0 leash-"), 1);
}

impl Place {
    fn waits_until_done(&self) -> String {
        let read = || std::fs::read_to_string(self.0.join("run.jsonl")).unwrap();
        self.waits_for(|_| read().contains("\"run.done\""));
        let all = read();
        let last = all.lines().find(|l| l.contains("\"run.done\"")).unwrap();
        let last: serde_json::Value = serde_json::from_str(last).unwrap();
        last["data"]["output"].as_str().unwrap().to_string()
    }

    fn begun(&self) -> Child {
        let journal = self.0.join("run.jsonl");
        let args = ["run", ".", "--as", "owner", "--journal"];
        let mut c = self.command(&args);
        c.arg(journal).stdout(Stdio::null()).stderr(Stdio::null());
        c.spawn().unwrap()
    }
}

/// The engine is killed while the program is at work: the run that goes on
/// finds its container, and does not run it a second time.
#[test]
fn a_call_that_was_cut_off_is_found_again() {
    if !can() {
        return;
    }
    for (name, ends_first) in [("cut-off", false), ("cut-off-late", true)] {
        let p = Place::new(
            name,
            &format!(
                r#"{HEAD}
tools box {{ image: "python:3"  allow: [sh]  root: "work" }}
main() -> Text {{
  call sh(args: ["-c", "echo begun >> log; echo first; while [ ! -e go ]; do sleep 0.05; done; echo second; echo no >&2; exit 4"]) -> r: ProcessReply
  return "{{r.code}} {{r.output}}{{r.errors}}"
}}
"#
            ),
        );
        let log = p.0.join("p/work/log");
        let mut c = p.begun();
        p.waits_for(|_| log.exists());
        c.kill().unwrap();
        c.wait().unwrap();
        assert_eq!(p.left().len(), 1);
        let go = p.0.join("p/work/go");
        if ends_first {
            std::fs::write(&go, "").unwrap();
            std::thread::sleep(Duration::from_millis(500));
        } else {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(700));
                std::fs::write(&go, "").unwrap();
            });
        }
        assert_eq!(p.run(&[]).unwrap(), "4 first\nsecond\nno");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "begun\n");
        assert_eq!(p.asked_for("run ").len(), 1);
        assert!(p.left().is_empty());
    }
}

/// One that was to read its input may have been given half of it: it is run
/// again, and what it was is removed first.
#[test]
fn one_that_reads_its_input_is_run_again() {
    if !can() {
        return;
    }
    let p = Place::new(
        "input",
        &format!(
            r#"{HEAD}
tools box {{ image: "python:3"  allow: [sh]  root: "work" }}
main() -> Text {{
  call sh(args: ["-c", "echo begun >> log; cat; [ -e go ] || sleep 60"], stdin: "words") -> r: Text
  return r
}}
"#
        ),
    );
    let log = p.0.join("p/work/log");
    let mut c = p.begun();
    p.waits_for(|_| log.exists());
    c.kill().unwrap();
    c.wait().unwrap();
    std::fs::write(p.0.join("p/work/go"), "").unwrap();
    assert_eq!(p.run(&[]).unwrap(), "words");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "begun\nbegun\n");
    assert!(p.left().is_empty());
}

#[test]
fn a_container_is_kept_as_long_as_the_set_says() {
    if !can() {
        return;
    }
    let p = Place::new(
        "kept",
        &format!(
            r#"{HEAD}
tools stays {{ image: "python:3"  allow: [sh]  cleanup: never }}
tools goes {{ image: "python:3"  allow: [cat]  cleanup: after 1s }}
main() -> Text {{
  call sh(args: ["-c", "echo a"], name: "one") -> a: Text
  try {{ call sh(args: ["-c", "echo b"], name: "one") }} on fail {{ notify owner "{{failure_reason}}"  skip }}
  call sh(args: ["-c", "exit 5"]) -> r: ProcessReply
  call cat(args: [], stdin: "x") -> x: Text
  return "{{a.trim}} {{r.code}} {{x}}"
}}
"#
        ),
    );
    assert_eq!(p.run(&[]).unwrap(), "a 5 x");
    let journal = std::fs::read_to_string(p.0.join("run.jsonl")).unwrap();
    assert!(
        journal.contains("there is a container named `one` already"),
        "{journal}"
    );
    assert_eq!(p.left().len(), 3, "{:?}", p.left());
    std::thread::sleep(Duration::from_millis(2500));
    // The next run to begin one removes those whose time is over.
    std::fs::remove_file(p.0.join("run.jsonl")).unwrap();
    let _ = p.run(&[]);
    p.waits_for(|p| !p.asked_for("rm leash-").is_empty());
    let kept = p.left().iter().filter(|n| *n == "one").count();
    assert_eq!(kept, 1);
}

#[test]
fn a_program_that_takes_too_long_goes_with_its_container() {
    if !can() {
        return;
    }
    let p = Place::new(
        "late",
        &format!(
            r#"{HEAD}
tools box {{ image: "python:3"  allow: [sh]  timeout: 1s }}
tools room {{ image: "python:3"  allow: [sleep]  container: per run  timeout: 1s }}
main() -> Text {{
  try {{ call sh(args: ["-c", "sleep 60"]) }} on fail {{ notify owner "A: {{failure_reason}}"  skip }}
  x = race {{
    call sh(args: ["-c", "sleep 60"]) -> t: Text
    yield t
  }} or {{
    wait 200ms
    yield "first"
  }}
  return x
}}
"#
        ),
    );
    let began = Instant::now();
    assert_eq!(p.run(&[]).unwrap(), "first");
    assert!(
        began.elapsed() < Duration::from_secs(15),
        "{:?}",
        began.elapsed()
    );
    let journal = std::fs::read_to_string(p.0.join("run.jsonl")).unwrap();
    let why = "A: `call sh`: `sh` did not finish within 1s and was stopped, with its container";
    assert!(journal.contains(why), "{journal}");
    assert_eq!(p.asked_for("kill leash-").len(), 2);
    assert!(p.left().is_empty());
}

#[test]
fn what_cannot_begin_is_said_plainly() {
    if !can() {
        return;
    }
    let of = |name: &str, image: &str, more: &str| {
        let p = Place::new(
            name,
            &format!(
                r#"{HEAD}
tools box {{ image: "{image}"  allow: [sh, nosuchprogram]  {more} }}
main(p: Bool = false) -> Text {{
  if p {{ call nosuchprogram(args: []) }}
  call sh(args: ["-c", "echo ran"]) -> t: Text
  return t
}}
"#
            ),
        );
        p
    };
    let p = of("no-program", "python:3", "");
    let e = p.run(&["p=true"]).unwrap_err();
    let why = "the image `python:3` has no program `nosuchprogram`";
    assert!(e.contains(why), "{e}");
    assert!(p.left().is_empty());

    let p = of("no-program-of-the-run", "python:3", "container: per run");
    let e = p.run(&["p=true"]).unwrap_err();
    assert!(e.contains(why), "{e}");
    assert!(p.left().is_empty());

    let p = of("no-image", "gone:1", "");
    let e = p.run(&[]).unwrap_err();
    let why = "the image `gone:1` could not be fetched: manifest for gone:1 not found";
    assert!(e.contains(why), "{e}");

    let p = of("never-fetched", "far:1", "pull: never");
    let e = p.run(&[]).unwrap_err();
    assert!(
        e.contains("`far:1` is not on this machine, and `pull: never`"),
        "{e}"
    );
    assert!(p.asked_for("pull").is_empty());

    let p = of("fetched", "far:1", "");
    assert_eq!(p.run(&[]).unwrap(), "ran");
    assert_eq!(p.asked_for("pull").len(), 1);

    let p = of("fetched-always", "python:3", "pull: always");
    assert_eq!(p.run(&[]).unwrap(), "ran");
    assert_eq!(p.asked_for("pull").len(), 1);

    let p = of("option", "python:3", "options: [\"--nosuch\"]");
    let e = p.run(&[]).unwrap_err();
    let why = "no container of `python:3` could be begun: unknown flag: --nosuch";
    assert!(e.contains(why), "{e}");

    let p = of("no-runner", "python:3", "");
    std::fs::remove_file(p.0.join("bin/docker")).unwrap();
    let e = p.run(&[]).unwrap_err();
    assert!(
        e.contains("which LEASH_CONTAINERS names, is not on this machine"),
        "{e}"
    );
}

#[test]
fn a_program_goes_on_beside_the_run() {
    if !can() {
        return;
    }
    let p = Place::new(
        "beside",
        &format!(
            r#"{HEAD}
use tools {{ start_process, process_output, stop_process }}
tools box {{ image: "python:3"  allow: [sh]  root: "work" }}
main() -> Text {{
  call start_process(program: "sh", args: ["-c", "echo up; touch up; sleep 60"]) -> a: Text
  repeat up to 200 until here.contains("up") {{
    call sh(args: ["-c", "ls; sleep 0.05"]) -> here: Text
  }}
  call process_output(id: a) -> o: Text
  call stop_process(id: a) -> s: Text
  call start_process(program: "sh", args: ["-c", "sleep 61"]) -> b: Text
  return "{{o}}|{{s}}"
}}
"#
        ),
    );
    let out = p.run(&[]).unwrap();
    assert!(
        out.starts_with("up\n[`sh -c echo up; touch up; sleep 60` (p1) is running"),
        "{out}"
    );
    assert!(out.contains("(p1) was stopped"), "{out}");
    // What it left running is stopped when the run ends.
    assert!(p.left().is_empty(), "{:?}", p.left());
}

#[test]
fn a_sealed_container_only_reads() {
    // It speaks to nobody, writes in no folder that stays, and is gone with
    // the call: it may be given a text from outside.
    let of = |more: &str, reads: &str| {
        format!(
            r#"{HEAD}
tools box {{ image: "python:3"  allow: [cat]  {more} }}
main(t: Text untrusted) -> Text {{
  call cat(args: [], stdin: t) -> a: Text
  return a
}}
test "x" {{
  run main(t: "hello") as owner
  tool cat returns "HELLO"
  expect result == "HELLO"
}}
{reads}"#
        )
    };
    let p = program(&of("volumes: { \"refs\": \"/refs\" read only }", ""));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
    for more in [
        "network: any",
        "network: \"shop\"",
        "root: \"work\"",
        "volumes: { \"out\": \"/out\" }",
        "container: per run",
        "options: [\"--privileged\"]",
        "reads: []",
    ] {
        refused(&of(more, ""), "`call cat` acts");
    }
    program(&of("network: any  reads: all", ""));
}

#[test]
fn what_a_set_may_say_of_a_container() {
    let of =
        |set: &str| format!("{HEAD}tools box {{ {set} }}\nmain() -> Text {{ return \"x\" }}\n");
    for (set, why) in [
        ("image: \"\"", "`image` is the name of an image"),
        ("image: \"python 3\"", "`image` is the name of an image"),
        (
            "allow: [sh]  network: any",
            "`network` is of a container, and the set names no image",
        ),
        ("image: \"a\"  image: \"b\"", "`image` is said twice"),
        (
            "image: \"a\"  url: \"https://x.example\"",
            "it has no `url`",
        ),
        (
            "image: \"a\"  paths: any",
            "`paths` is for programs of this machine",
        ),
        (
            "image: \"a\"  root: \".\"",
            "is given to no container: name a folder in it",
        ),
        (
            "image: \"a\"  volumes: { \"/etc\": \"/etc\" }",
            "is one inside the program's directory",
        ),
        (
            "image: \"a\"  volumes: { \"a/../..\": \"/x\" }",
            "is one inside the program's directory",
        ),
        (
            "image: \"a\"  volumes: { \"./\": \"/x\" }",
            "is the program's directory itself",
        ),
        (
            "image: \"a\"  volumes: { \"d\": \"x\" }",
            "the whole path at which the container sees",
        ),
        (
            "image: \"a\"  volumes: { \"d\": \"/\" }",
            "the whole path at which the container sees",
        ),
        (
            "image: \"a\"  root: \"w\"  volumes: { \"d\": \"/work\" }",
            "seen at \"/work\" (`root` is there)",
        ),
        ("image: \"a\"  ports: { 80: 80 }", "`network: any`"),
        (
            "image: \"a\"  network: any  ports: { 0: 80 }",
            "this machine's port, and the container's",
        ),
        (
            "image: \"a\"  network: [\"pypi.org\"]",
            "A list of hosts is for the code a model writes",
        ),
        ("image: \"a\"  network: host", "`network` is `none`"),
        ("image: \"a\"  pull: sometimes", "`pull` says when"),
        (
            "image: \"a\"  container: per agent",
            "`container` is `per call`",
        ),
        ("image: \"a\"  cleanup: 2h", "`cleanup` says when"),
        ("image: \"a\"  memory: 1", "`tools`: `memory` takes a size"),
        (
            "image: \"a\"  options: [\"--rm\"]",
            "`cleanup` says what becomes of a container",
        ),
        (
            "image: \"a\"  options: [\"--name=x\"]",
            "`--name` is said by the engine itself",
        ),
        ("image: \"a\"  options: [\"sh\"]", "not \"sh\""),
        (
            "image: \"a\"  once: [box]",
            "`once:` and `pending:` are for the tools of a server",
        ),
        (
            "allow: [\"/bin/sh\" as sh]",
            "`allow` names programs on the PATH",
        ),
        (
            "image: \"a\"  allow: [\"/bin/../x\" as sh]",
            "`allow` names programs on the PATH",
        ),
    ] {
        refused(&of(set), why);
    }
    program(&of("image: \"ghcr.io/a/b@sha256:00\"  allow: [\"/opt/app/run\" as go, sh]  network: \"shop\"  ports: { 8080: 80, 8081: 81 }  pull: missing  container: per call  cleanup: after 2h  options: [\"--gpus\", \"all\"]"));
    // A run's container has the engine's name.
    refused(
        &format!("{HEAD}tools box {{ image: \"a\"  allow: [sh]  container: per run }}\nmain() -> Text {{ call sh(args: [], name: \"x\") -> t: Text  return t }}\n"),
        "name",
    );
}
