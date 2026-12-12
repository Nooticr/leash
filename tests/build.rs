//! A model's server that the machine does not have is built by the engine,
//! once, and found again by the next run. Played here with a stand-in for
//! the project's repository: a few lines of C++ that CMake builds into a
//! program of the right name.

#![cfg(unix)]

use serde_json::json;
use spina::{Engine, Outcome, Program};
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
    const char *script = std::getenv("SPINA_TEST_SERVER");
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
            "user.name=spina",
            "-c",
            "user.email=spina@example.invalid",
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

/// A repository that builds into `program`, where a mirror would keep it.
fn stand_in(sources: &Path, repo: &str, program: &str) -> String {
    let dir = sources.join(repo);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("CMakeLists.txt"),
        format!(
            "cmake_minimum_required(VERSION 3.10)\nproject(stand_in CXX)\nadd_executable({program} main.cpp)\nset_target_properties({program} PROPERTIES RUNTIME_OUTPUT_DIRECTORY ${{CMAKE_BINARY_DIR}}/bin)\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("main.cpp"), MAIN).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "a stand-in"]);
    git(&dir, &["rev-parse", "HEAD"])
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
    let missing = spina::server_build::missing_tools();
    if !missing.is_empty() {
        eprintln!("not played: this machine has no {}", missing.join(", "));
        return;
    }
    let root: PathBuf = std::env::temp_dir().join(format!("spina-build-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (sources, servers, dir) = (
        root.join("sources"),
        root.join("servers"),
        root.join("desk"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.spina"), DESK).unwrap();
    std::fs::write(dir.join("tiny.gguf"), "not a model").unwrap();
    std::fs::write(root.join("serve.py"), SERVER).unwrap();
    let commit = stand_in(&sources, "ggml-org/llama.cpp", "llama-server");
    stand_in(&sources, "leejet/stable-diffusion.cpp", "sd-server");

    // A machine with none of these servers, whatever this one has.
    let path: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .filter(|d| {
            !["llama-server", "sd-server", "whisper-server"]
                .iter()
                .any(|p| d.join(p).is_file())
        })
        .collect();
    std::env::set_var("PATH", std::env::join_paths(path).unwrap());
    std::env::set_var("SPINA_TEST_SERVER", root.join("serve.py"));
    std::env::set_var("SPINA_SERVERS", &servers);
    std::env::set_var("SPINA_SOURCES_URL", format!("file://{}", sources.display()));
    std::env::remove_var("SPINA_BUILD");

    // Nothing is there yet, and doctor says what will happen.
    assert!(spina::server_build::built("llama-server").is_none());
    assert!(spina::server_build::state("llama-server")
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
        spina::server_build::built("llama-server"),
        Some(built.clone())
    );
    // What it was built from is kept beside it; its sources are not.
    let (from, at) = spina::server_build::origin("llama-server").unwrap();
    assert!(from.ends_with("/ggml-org/llama.cpp"), "{from}");
    assert_eq!(at, commit);
    assert!(!servers.join("src/llama-server").exists());
    assert!(!servers.join("llama-server.lock").exists());
    assert!(spina::server_build::state("llama-server").starts_with("built by the engine"));
    // The build is not a turn: the task took one.
    assert_eq!(told.matches("\"task.attempt_failed\"").count(), 0, "{told}");

    // The next run finds it: nothing is fetched or built, even with the
    // sources gone.
    let was = built.metadata().unwrap().modified().unwrap();
    std::env::set_var(
        "SPINA_SOURCES_URL",
        format!("file://{}", root.join("nowhere").display()),
    );
    let (outcome, told) = run(&dir, "second.jsonl");
    assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}\n{told}");
    assert_eq!(built.metadata().unwrap().modified().unwrap(), was);

    // A server whose sources hold other repositories is fetched with them.
    std::env::set_var("SPINA_SOURCES_URL", format!("file://{}", sources.display()));
    let sd = spina::server_build::server("sd-server").unwrap();
    assert_eq!(sd, servers.join("bin/sd-server"));

    // A build that fails says where, with the end of its log, and leaves
    // nothing that would pass for a server.
    std::env::set_var("SPINA_SERVERS", root.join("elsewhere"));
    std::env::set_var(
        "SPINA_SOURCES_URL",
        format!("file://{}", root.join("nowhere").display()),
    );
    let (outcome, told) = run(&dir, "third.jsonl");
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
    assert!(
        told.contains("`llama-server` could not be built: fetching its sources failed"),
        "{told}"
    );
    assert!(spina::server_build::built("llama-server").is_none());
    assert!(!root.join("elsewhere/llama-server.lock").exists());

    // The same engine does not try a failed build again: a task's next
    // attempt is told the same at once.
    let log = root.join("elsewhere/llama-server.log");
    std::fs::remove_file(&log).unwrap();
    assert!(spina::server_build::server("llama-server")
        .unwrap_err()
        .contains("fetching its sources failed"));
    assert!(!log.exists());

    // Told not to build, the engine says what to install and builds nothing.
    std::env::set_var("SPINA_BUILD", "off");
    std::env::set_var("SPINA_SOURCES_URL", format!("file://{}", sources.display()));
    let (outcome, told) = run(&dir, "fourth.jsonl");
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
    assert!(
        told.contains("`SPINA_BUILD` says not to build it"),
        "{told}"
    );
    assert!(
        told.contains("Install llama.cpp (its `llama-server`)"),
        "{told}"
    );
    assert!(spina::server_build::built("llama-server").is_none());
    assert!(
        spina::server_build::state("llama-server").contains("`SPINA_BUILD` says not to build it")
    );

    // A program the engine has no recipe for is the machine's to have.
    assert!(spina::server_build::server("my-own-server")
        .unwrap_err()
        .contains("install it"));
    assert!(spina::server_build::state("my-own-server").starts_with("NOT on this machine"));
    let _ = std::fs::remove_dir_all(&root);
}
