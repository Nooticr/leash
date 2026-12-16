//! A model's server that the machine does not have is built by the engine,
//! once, and found again by the next run. Played here with a stand-in for
//! the project's repository: a few lines of C++ that CMake builds into a
//! program of the right name.

#![cfg(unix)]

use leash::{Engine, Outcome, Program};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What the stand-in program runs once built: a server that answers as an
/// OpenAI-shaped one does, on the port it is given.
const SERVER: &str = r#"
import json, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
port = int(sys.argv[sys.argv.index("--port") + 1])
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def reply(self, body):
        b = json.dumps(body).encode()
        self.send_response(200); self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self): self.reply({"data": [{"id": "m"}]})
    def do_POST(self):
        self.rfile.read(int(self.headers["content-length"]))
        self.reply({"choices": [{"message": {"role": "assistant",
            "content": json.dumps({"note": "hello from a server the engine built"})}}],
            "usage": {"prompt_tokens": 3, "completion_tokens": 4}})
HTTPServer(("127.0.0.1", port), H).serve_forever()
"#;

const MAIN: &str = r#"
#include <cstdlib>
#include <unistd.h>
#include <vector>
int main(int argc, char **argv) {
    const char *script = std::getenv("LEASH_TEST_SERVER");
    if (!script) return 2;
    std::vector<char *> args;
    args.push_back((char *)"python3");
    args.push_back((char *)script);
    for (int i = 1; i < argc; i++) args.push_back(argv[i]);
    args.push_back(nullptr);
    execvp("python3", args.data());
    return 3;
}
"#;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=leash",
            "-c",
            "user.email=leash@example.invalid",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repository that builds into `program`, where a mirror would keep it:
/// a library and a program, and the options a real server's build has for
/// graphics cards (none of which this machine can build for, but one).
fn stand_in(sources: &Path, repo: &str, program: &str) -> String {
    let dir = sources.join(repo);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("CMakeLists.txt"),
        format!(
            r#"cmake_minimum_required(VERSION 3.10)
project(stand_in CXX)
option(GGML_CUDA "" OFF)
option(GGML_VULKAN "" OFF)
if(GGML_CUDA)
  message(FATAL_ERROR "no toolkit for that card here")
endif()
add_library(part STATIC part.cpp)
add_executable({program} main.cpp)
target_link_libraries({program} PRIVATE part)
set_target_properties({program} PROPERTIES RUNTIME_OUTPUT_DIRECTORY ${{CMAKE_BINARY_DIR}}/bin)
if(EXISTS ${{CMAKE_SOURCE_DIR}}/inner/inner.txt)
  file(WRITE ${{CMAKE_BINARY_DIR}}/bin/inner.txt "with what is inside")
endif()
"#
        ),
    )
    .unwrap();
    std::fs::write(dir.join("part.cpp"), "int part() { return 0; }\n").unwrap();
    std::fs::write(dir.join("main.cpp"), MAIN).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "a stand-in"]);
    git(&dir, &["rev-parse", "HEAD"])
}

/// A recipe for a stand-in, as the engine holds one for each real server.
fn recipe(
    program: &'static str,
    repo: &'static str,
    commit: &str,
    nested: &'static [leash::server_build::Nested],
) -> leash::server_build::Recipe {
    leash::server_build::Recipe {
        program,
        project: "a stand-in",
        repo,
        commit: Box::leak(commit.to_string().into_boxed_str()),
        tree: "",
        flags: &[],
        nested,
        cuda: &["-DGGML_CUDA=ON"],
        vulkan: &["-DGGML_VULKAN=ON"],
        metal: &[],
    }
}

/// A folder served over http on this machine, until the test is over.
struct Served(std::process::Child, u16);
impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn serve(dir: &Path) -> Served {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new("python3")
        .args(["-m", "http.server", "--bind", "127.0.0.1"])
        .arg(port.to_string())
        .current_dir(dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Served(child, port)
}

fn sha256(path: &Path) -> String {
    let out = Command::new("python3")
        .args([
            "-c",
            "import hashlib,sys;print(hashlib.sha256(open(sys.argv[1],'rb').read()).hexdigest())",
        ])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

const DESK: &str = r#"
agent small { provider: local model: "tiny.gguf" max_turns: 2 }
use roles { owner }
workflow main() -> Text {
  agent: small
  on fail { retry 0 then notify owner "x" then abort }
  task t -> note: Text { goal: "Say hello" ensure note.contains("hello") }
  ensure note.exists
  return note
}"#;

fn run(dir: &Path, journal: &str) -> (Outcome, String) {
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let journal = dir.join(journal);
    let r = Engine::live(&p)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    (
        r.outcome,
        std::fs::read_to_string(&journal).unwrap_or_default(),
    )
}

#[test]
fn a_server_the_machine_lacks_is_built_once_and_found_again() {
    if !leash::server_build::missing_tools().is_empty() {
        eprintln!("not played: this machine has no build tools of its own");
        return;
    }
    let root: PathBuf = std::env::temp_dir().join(format!("leash-build-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (sources, servers, dir) = (
        root.join("sources"),
        root.join("servers"),
        root.join("desk"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), DESK).unwrap();
    std::fs::write(dir.join("tiny.gguf"), "not a model").unwrap();
    std::fs::write(root.join("serve.py"), SERVER).unwrap();
    let commit = stand_in(&sources, "ggml-org/llama.cpp", "llama-server");
    stand_in(&sources, "leejet/stable-diffusion.cpp", "sd-server");
    // What the image server's sources hold inside their own.
    let inner = sources.join("leejet/ggml");
    std::fs::create_dir_all(&inner).unwrap();
    std::fs::write(inner.join("inner.txt"), "inside").unwrap();
    git(&inner, &["init", "-q"]);
    git(&inner, &["add", "."]);
    git(&inner, &["commit", "-q", "-m", "inside"]);
    let inner_commit = git(&inner, &["rev-parse", "HEAD"]);

    // A machine with none of these servers, whatever this one has, and no
    // graphics card it could build for.
    let path: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .filter(|d| {
            !["llama-server", "sd-server", "whisper-server"]
                .iter()
                .any(|p| d.join(p).is_file())
        })
        .collect();
    std::env::set_var("PATH", std::env::join_paths(path).unwrap());
    std::env::set_var("LEASH_TEST_SERVER", root.join("serve.py"));
    std::env::set_var("LEASH_SERVERS", &servers);
    std::env::set_var("LEASH_SOURCES_URL", format!("file://{}", sources.display()));
    std::env::set_var("LEASH_GPU", "off");
    std::env::remove_var("LEASH_TOOLS");
    std::env::remove_var("LEASH_GIT");
    // The stand-ins are not at the commits the engine names for the real
    // servers: the sources of the day, here.
    std::env::set_var("LEASH_BUILD", "latest");

    // Nothing is there yet, and doctor says what will happen.
    assert!(leash::server_build::built("llama-server").is_none());
    assert!(leash::server_build::state("llama-server")
        .contains("the engine builds it at the first run"));

    // The program names a model and is run: that is all.
    let (outcome, told) = run(&dir, "first.jsonl");
    assert!(
        matches!(outcome, Outcome::Done(ref v) if v == "hello from a server the engine built"),
        "{outcome:?}\n{told}"
    );
    let built = servers.join("bin/llama-server");
    assert!(built.is_file());
    assert_eq!(
        leash::server_build::built("llama-server"),
        Some(built.clone())
    );
    // What it was built from and for is kept beside it; its sources are not.
    let (from, at) = leash::server_build::origin("llama-server").unwrap();
    assert!(from.ends_with("/ggml-org/llama.cpp"), "{from}");
    assert_eq!(at, commit);
    assert_eq!(
        leash::server_build::built_for("llama-server").as_deref(),
        Some("cpu")
    );
    assert!(!servers.join("src/llama-server").exists());
    assert!(!servers.join("llama-server.lock").exists());
    // The engine says what the processor has; the compiler is not left to
    // guess it, and what the build uses is written down.
    let record = servers.join("bin/llama-server.txt");
    let kept = std::fs::read_to_string(&record).unwrap();
    assert_eq!(
        kept.lines().nth(4),
        Some(leash::server_build::cpu().join(" ").as_str()),
        "{kept}"
    );
    if cfg!(target_arch = "x86_64") {
        let log = std::fs::read_to_string(servers.join("llama-server.log")).unwrap();
        assert!(log.contains("-DGGML_NATIVE=OFF"), "{log}");
        assert!(
            log.contains("-DGGML_AVX2=ON") || log.contains("-DGGML_AVX2=OFF"),
            "{log}"
        );
    }
    // It is not the version this engine names, and doctor says so.
    let state = leash::server_build::state("llama-server");
    assert!(state.starts_with("built by the engine"), "{state}");
    assert!(
        state.contains(&format!("version {}", &commit[..7])),
        "{state}"
    );
    assert!(state.contains("for the processor"), "{state}");
    assert!(state.contains("--rebuild yes"), "{state}");
    // The build is not a turn: the task took one.
    assert_eq!(told.matches("\"task.attempt_failed\"").count(), 0, "{told}");

    // The next run finds it: nothing is fetched or built, even with the
    // sources gone.
    let was = built.metadata().unwrap().modified().unwrap();
    std::env::set_var(
        "LEASH_SOURCES_URL",
        format!("file://{}", root.join("nowhere").display()),
    );
    let (outcome, told) = run(&dir, "second.jsonl");
    assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}\n{told}");
    assert_eq!(built.metadata().unwrap().modified().unwrap(), was);

    // A server built for a processor that had more than this one (a
    // folder carried from another machine) is not run: it is built again.
    std::env::set_var("LEASH_SOURCES_URL", format!("file://{}", sources.display()));
    let mut lines: Vec<String> = kept.lines().map(String::from).collect();
    lines[4] = format!("{} AVX9000", lines[4]).trim().to_string();
    std::fs::write(&record, lines.join("\n") + "\n").unwrap();
    assert!(leash::server_build::built("llama-server").is_none());
    let state = leash::server_build::state("llama-server");
    assert!(state.contains("for another processor"), "{state}");
    assert!(state.contains("AVX9000"), "{state}");
    assert_eq!(leash::server_build::server("llama-server").unwrap(), built);
    assert_eq!(std::fs::read_to_string(&record).unwrap(), kept);
    let was = built.metadata().unwrap().modified().unwrap();

    // A server whose sources hold another repository is fetched with it.
    let sd = leash::server_build::server("sd-server").unwrap();
    assert_eq!(sd, servers.join("bin/sd-server"));
    assert!(std::fs::read_to_string(servers.join("sd-server.log"))
        .unwrap()
        .contains("/leejet/ggml"));

    // Asked for, it is built again, and the old one serves until then.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(leash::server_build::rebuild("llama-server").unwrap(), built);
    assert!(built.metadata().unwrap().modified().unwrap() > was);
    assert!(leash::server_build::rebuild("my-own-server")
        .unwrap_err()
        .contains("not a server the engine builds"));

    // A version written down is the one fetched, whatever came after it.
    std::env::remove_var("LEASH_BUILD");
    let llama = sources.join("ggml-org/llama.cpp");
    std::fs::write(llama.join("later.txt"), "a later day").unwrap();
    git(&llama, &["add", "."]);
    git(&llama, &["commit", "-q", "-m", "later"]);
    let later = git(&llama, &["rev-parse", "HEAD"]);
    assert_ne!(later, commit);
    git(&llama, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    leash::server_build::make(&recipe("llama-server", "ggml-org/llama.cpp", &commit, &[])).unwrap();
    assert_eq!(
        leash::server_build::origin("llama-server").unwrap().1,
        commit
    );
    // The engine's version and the built one agree: doctor asks nothing.
    // (The real recipe names another commit, so this one still says so.)
    assert!(leash::server_build::state("llama-server").contains(&commit[..7]));

    // A graphics card the machine cannot be built for after all: the
    // processor, and the log says why.
    std::env::set_var("LEASH_GPU", "cuda");
    leash::server_build::make(&recipe("llama-server", "ggml-org/llama.cpp", &commit, &[])).unwrap();
    assert_eq!(
        leash::server_build::built_for("llama-server").as_deref(),
        Some("cpu")
    );
    let log = std::fs::read_to_string(servers.join("llama-server.log")).unwrap();
    assert!(log.contains("-DGGML_CUDA=ON"), "{log}");
    assert!(log.contains("no toolkit for that card here"), "{log}");
    assert!(log.contains("for the processor instead"), "{log}");
    // One it can be built for.
    std::env::set_var("LEASH_GPU", "vulkan");
    leash::server_build::make(&recipe("llama-server", "ggml-org/llama.cpp", &commit, &[])).unwrap();
    assert_eq!(
        leash::server_build::built_for("llama-server").as_deref(),
        Some("vulkan")
    );
    assert!(leash::server_build::state("llama-server").contains("for vulkan"));
    std::env::set_var("LEASH_GPU", "off");

    // Without git, the same version comes as the archive its host makes of
    // it, and what its sources hold inside comes at the commit written down.
    let archives = root.join("archives");
    for (repo, at) in [
        ("ggml-org/llama.cpp", &commit),
        ("leejet/ggml", &inner_commit),
    ] {
        let to = archives.join(repo).join("archive");
        std::fs::create_dir_all(&to).unwrap();
        git(
            &sources.join(repo),
            &[
                "archive",
                "--format=tar.gz",
                &format!("--prefix=name-{at}/"),
                "-o",
                to.join(format!("{at}.tar.gz")).to_str().unwrap(),
                at,
            ],
        );
    }
    let served = serve(&archives);
    std::env::set_var(
        "LEASH_SOURCES_URL",
        format!("http://127.0.0.1:{}", served.1),
    );
    std::env::set_var("LEASH_GIT", "off");
    let nested: &'static [leash::server_build::Nested] =
        Box::leak(Box::new([leash::server_build::Nested {
            path: "inner",
            repo: "leejet/ggml",
            commit: Box::leak(inner_commit.clone().into_boxed_str()),
            tree: "",
        }]));
    let before = built.metadata().unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    leash::server_build::make(&recipe(
        "llama-server",
        "ggml-org/llama.cpp",
        &commit,
        nested,
    ))
    .unwrap();
    assert!(built.metadata().unwrap().modified().unwrap() > before);
    let log = std::fs::read_to_string(servers.join("llama-server.log")).unwrap();
    assert!(
        log.contains(&format!("/ggml-org/llama.cpp/archive/{commit}.tar.gz")),
        "{log}"
    );
    assert!(
        log.contains(&format!("/leejet/ggml/archive/{inner_commit}.tar.gz")),
        "{log}"
    );
    assert!(!log.contains("git"), "{log}");
    // The sources of the day have no archive to name.
    std::env::set_var("LEASH_BUILD", "latest");
    assert!(leash::server_build::make(&recipe(
        "sd-server",
        "leejet/stable-diffusion.cpp",
        &commit,
        &[]
    ))
    .unwrap_err()
    .contains("are fetched with git"));
    std::env::remove_var("LEASH_GIT");

    // A tool the engine fetches for itself is the file it names, or
    // nothing: laid out whole, its program still a program.
    let wheel = archives.join("tool-1.0-any.whl");
    let made = Command::new("python3")
        .args(["-c", r##"
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED)
i = zipfile.ZipInfo("tool/bin/tool"); i.external_attr = 0o755 << 16; i.compress_type = zipfile.ZIP_DEFLATED
z.writestr(i, "#!/bin/sh\necho a tool the engine fetched\n")
z.writestr("tool/share/notes.txt", "notes")
z.close()
"##])
        .arg(&wheel)
        .status()
        .unwrap();
    assert!(made.success());
    let url: &'static str =
        Box::leak(format!("http://127.0.0.1:{}/tool-1.0-any.whl", served.1).into_boxed_str());
    let (os, arch, _) = leash::tools::platform();
    let package = |sha256: &str| -> &'static [leash::tools::Package] {
        Box::leak(Box::new([leash::tools::Package {
            os,
            arch,
            libc: "",
            file: "tool-1.0-any.whl",
            url,
            sha256: Box::leak(sha256.to_string().into_boxed_str()),
        }]))
    };
    let tool = |sha256: &str| leash::tools::Tool {
        name: "tool",
        version: "1.0",
        program: "tool/bin/tool",
        packages: package(sha256),
    };
    // Not the file that was named: nothing of it is kept.
    let wrong = tool(&"0".repeat(64));
    let why = wrong.get(&servers).unwrap_err();
    assert!(why.contains("is not the file the engine knows"), "{why}");
    assert!(wrong.fetched(&servers).is_none());
    assert!(!servers.join("tools/tool-1.0").exists());
    // The file that was named.
    let right = tool(&sha256(&wheel));
    let program = right.get(&servers).unwrap();
    assert_eq!(program, servers.join("tools/tool-1.0/tool/bin/tool"));
    let said = Command::new(&program).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&said.stdout).trim(),
        "a tool the engine fetched"
    );
    // Found again without the network.
    drop(served);
    assert_eq!(right.get(&servers).unwrap(), program);

    // A build that fails says where, with the end of its log, and leaves
    // nothing that would pass for a server.
    std::env::set_var("LEASH_SERVERS", root.join("elsewhere"));
    std::env::set_var(
        "LEASH_SOURCES_URL",
        format!("file://{}", root.join("nowhere").display()),
    );
    let (outcome, told) = run(&dir, "third.jsonl");
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
    assert!(
        told.contains("`llama-server` could not be built: fetching its sources failed"),
        "{told}"
    );
    assert!(leash::server_build::built("llama-server").is_none());
    assert!(!root.join("elsewhere/llama-server.lock").exists());

    // The same engine does not try a failed build again: a task's next
    // attempt is told the same at once.
    let log = root.join("elsewhere/llama-server.log");
    std::fs::remove_file(&log).unwrap();
    assert!(leash::server_build::server("llama-server")
        .unwrap_err()
        .contains("fetching its sources failed"));
    assert!(!log.exists());

    std::env::set_var("LEASH_SOURCES_URL", format!("file://{}", sources.display()));

    // Told not to build, the engine says what to install and builds nothing.
    std::env::set_var("LEASH_BUILD", "off");
    let (outcome, told) = run(&dir, "fourth.jsonl");
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
    assert!(
        told.contains("`LEASH_BUILD` says not to build it"),
        "{told}"
    );
    assert!(
        told.contains("Install llama.cpp (its `llama-server`)"),
        "{told}"
    );
    assert!(leash::server_build::built("llama-server").is_none());
    assert!(
        leash::server_build::state("llama-server").contains("`LEASH_BUILD` says not to build it")
    );

    // A program the engine has no recipe for is the machine's to have.
    assert!(leash::server_build::server("my-own-server")
        .unwrap_err()
        .contains("install it"));
    assert!(leash::server_build::state("my-own-server").starts_with("NOT on this machine"));
    let _ = std::fs::remove_dir_all(&root);
}

/// The engine's own tools, fetched for real (some 250 MB, once) and used
/// to build a stand-in: what a machine with no compiler goes through.
///
///   cargo test --test build -- --ignored --nocapture
#[test]
#[ignore = "fetches CMake, Ninja and a compiler from the network"]
fn a_machine_without_tools_builds_with_the_engine_s_own() {
    let root: PathBuf = std::env::temp_dir().join(format!("leash-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let sources = root.join("sources");
    let commit = stand_in(&sources, "ggml-org/llama.cpp", "llama-server");
    // The tools are kept where the test is told, to be fetched once.
    let servers = std::env::var_os("LEASH_OWN_TOOLS_AT")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("servers"));
    std::env::set_var("LEASH_SERVERS", &servers);
    std::env::set_var("LEASH_SOURCES_URL", format!("file://{}", sources.display()));
    std::env::set_var("LEASH_TOOLS", "own");
    std::env::set_var("LEASH_GPU", "cuda");
    assert!(leash::server_build::state("llama-server").contains("the engine fetches"));
    let built =
        leash::server_build::make(&recipe("llama-server", "ggml-org/llama.cpp", &commit, &[]))
            .unwrap();
    assert!(built.is_file());
    let text = std::fs::read_to_string(servers.join("bin/llama-server.txt")).unwrap();
    // Its own compiler builds for the processor, whatever card is asked.
    assert!(text.contains("\ncpu\nown tools\n"), "{text}");
    assert_eq!(text.lines().count(), 5, "{text}");
    let log = std::fs::read_to_string(servers.join("llama-server.log")).unwrap();
    assert!(log.contains("-DCMAKE_CXX_COMPILER_ARG1=c++"), "{log}");
    assert!(!log.contains("-DGGML_CUDA=ON"), "{log}");
    for tool in [
        &leash::tools::CMAKE,
        &leash::tools::NINJA,
        &leash::tools::ZIG,
    ] {
        assert!(tool.fetched(&servers).is_some(), "{}", tool.name);
    }
    // What it built runs.
    let ran = Command::new(&built).status().unwrap();
    assert_eq!(ran.code(), Some(2));
    let _ = std::fs::remove_dir_all(&root);
}
