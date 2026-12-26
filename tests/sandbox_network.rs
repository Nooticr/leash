//! `sandbox { network: ["pypi.org"] }`: code a model writes speaks to the
//! hosts the program names, through the engine, and to nothing else.
#![cfg(target_os = "linux")]

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// Code runs here, and has `curl` to go out with.
fn here() -> bool {
    leash::code::available().is_ok()
        && leash::code::landlock_abi() > 0
        && leash::code::which("curl").is_some()
}

fn head(s: &mut TcpStream) -> String {
    let (mut got, mut one) = (vec![], [0u8; 1]);
    while !got.ends_with(b"\r\n\r\n") {
        match s.read(&mut one) {
            Ok(1) => got.push(one[0]),
            _ => break,
        }
    }
    String::from_utf8_lossy(&got).into_owned()
}

/// A server that keeps the heads of what it is asked and answers `said`. On
/// an address of this machine that no program takes for its own `localhost`.
fn server(said: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.2:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    let asked = Arc::new(Mutex::new(vec![]));
    let kept = asked.clone();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let h = head(&mut s);
            kept.lock().unwrap().push(h);
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}",
                said.len()
            );
        }
    });
    (at, asked)
}

fn project(name: &str, main: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-sandnet-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), main).unwrap();
    dir.to_string_lossy().into_owned()
}

fn program(sandbox: &str, policy: &str) -> String {
    format!(
        r#"
use roles {{ owner }}
use tools {{ run_shell }}
sandbox {{ {sandbox} }}
policy {{ {policy} }}
workflow main(script: Text) -> Text {{
  on fail {{ retry 0 then notify owner "x" then abort }}
  call run_shell(script: script) -> out: Text
  return out
}}
"#
    )
}

/// What the run answered or failed with, and its journal.
fn play(dir: &str, script: &str) -> (Result<String, String>, Vec<Value>) {
    let p = Program::load(dir).unwrap_or_else(|e| panic!("{e:?}"));
    let journal = format!("{dir}/run-{}.jsonl", script.len());
    let _ = std::fs::remove_file(&journal);
    let r = Engine::live(&p)
        .journal(&journal)
        .run(None, &json!({"script": script}), &json!({}), "owner")
        .unwrap();
    let said = match r.outcome {
        Outcome::Done(v) => Ok(v.as_str().unwrap_or_default().to_string()),
        Outcome::Failed(m) => Err(m),
        other => panic!("{other:?}"),
    };
    let lines = std::fs::read_to_string(&journal).unwrap();
    let events = lines.lines().map(|l| serde_json::from_str(l).unwrap());
    (said, events.collect())
}

#[test]
fn code_speaks_to_the_hosts_the_program_names_and_to_no_other() {
    if !here() {
        return;
    }
    let (at, asked) = server("from outside");
    let (other, unasked) = server("never said");
    let src = program(
        &format!("network: [\"{at}\"]"),
        "egress allow [\"127.0.0.2\"]",
    );
    let dir = project("named", &src);
    let (said, events) = play(&dir, &format!("curl -sS http://{at}/simple?x=1"));
    assert!(said.unwrap().contains("from outside"));
    let first = asked.lock().unwrap()[0].clone();
    assert!(first.starts_with("GET /simple?x=1 HTTP/1.1\r\n"), "{first}");
    assert!(first.contains(&format!("Host: {at}")), "{first}");
    // Its hosts are on record.
    let back = |e: &&Value| e["kind"] == "tool.returned";
    let e = events.iter().find(back).unwrap();
    assert_eq!(e["data"]["hosts"], json!(["127.0.0.2"]), "{e}");

    // A tunnel, which https goes through, and one connection after another.
    let twice = format!("for i in 1 2; do curl -sS --proxytunnel http://{at}/t; echo; done");
    let (said, _) = play(&dir, &twice);
    assert_eq!(said.unwrap().matches("from outside").count(), 2);

    // Another host, or another port of the same, is refused with its name.
    for place in [other.as_str(), "shop.example"] {
        let (said, _) = play(&dir, &format!("curl -sSf http://{place}/"));
        let why = said.unwrap_err();
        assert!(
            why.contains(&format!(
                "the network: `{place}` is not one of `sandbox {{ network: [{at}] }}`"
            )),
            "{why}"
        );
    }
    // And there is no way beside the one given.
    let (said, _) = play(&dir, &format!("curl -sS --noproxy '*' http://{at}/"));
    assert!(said.unwrap_err().contains("connect"));
    assert!(unasked.lock().unwrap().is_empty());
}

#[test]
fn an_address_of_the_machine_is_reached_only_if_the_policy_names_it() {
    if !here() {
        return;
    }
    let (at, asked) = server("from inside");
    let net = format!("network: [\"{at}\"]");
    let dir = project("private", &program(&net, ""));
    let (said, _) = play(&dir, &format!("curl -sSf http://{at}/"));
    let why = said.unwrap_err();
    assert!(
        why.contains("an address of this machine or its network"),
        "{why}"
    );
    assert!(asked.lock().unwrap().is_empty());

    // A policy that names other hosts is a refusal before anything runs.
    let src = program(
        "network: [\"pypi.org\"]",
        "egress allow [\"api.shop.example\"]",
    );
    let why = match Program::load(&project("policy", &src)) {
        Err(e) => e.join("\n"),
        Ok(_) => String::new(),
    };
    assert!(
        why.contains("code in the sandbox") && why.contains("pypi.org"),
        "{why}"
    );
}

#[test]
fn behind_a_proxy_the_code_goes_through_it() {
    if !here() {
        return;
    }
    // A proxy that leads everywhere: what it is asked is what counts.
    let (at, asked) = server("through the proxy");
    let dir = project("proxied", &program("network: [\"shop.invalid\"]", ""));
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["run", &dir, "--quiet", "yes"])
        .arg("script=curl -sS http://shop.invalid/a && curl -sS -o /dev/null --proxytunnel http://shop.invalid:443/b")
        .env("HTTP_PROXY", format!("http://who:p%40ss@{at}"))
        .env("HTTPS_PROXY", format!("http://who:p%40ss@{at}"))
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .current_dir(&dir)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(said.contains("through the proxy"), "{said} {out:?}");
    let asked = asked.lock().unwrap();
    assert!(
        asked[0].starts_with("GET http://shop.invalid/a HTTP/1.1\r\n"),
        "{asked:?}"
    );
    assert!(
        asked[1].starts_with("CONNECT shop.invalid:443 HTTP/1.1\r\n"),
        "{asked:?}"
    );
    for h in asked.iter() {
        assert!(
            h.contains("Proxy-Authorization: Basic d2hvOnBAc3M=\r\n"),
            "{h}"
        );
    }
}

#[test]
fn packages_installed_in_the_folder_are_found_by_the_code() {
    if !here() {
        return;
    }
    let src = program("root: \"work\"", "")
        .replace("run_shell }", "run_shell, run_python, run_js }")
        .replace(
            "  return out\n",
            r#"  call run_python(code: "import found; print(found.word)") -> py: Text
  call run_js(code: "console.log(require('found'))") -> js: Text
  return "{py} {js}"
"#,
        );
    if leash::code::which("node").is_none() || leash::code::which("python3").is_none() {
        return;
    }
    let dir = project("packages", &src);
    let (said, _) = play(
        &dir,
        "p=.venv/lib/python3.9/site-packages; mkdir -p $p node_modules/found; echo 'word = \"python\"' > $p/found.py; echo 'module.exports = \"node\"' > node_modules/found/index.js",
    );
    let said = said.unwrap();
    assert!(said.contains("python") && said.contains("node"), "{said}");
}

#[test]
fn what_the_program_says_of_the_network_is_checked() {
    let with = |s: &str| {
        let p = Program::parse(&program(s, ""));
        match p {
            Err(e) => e.join("\n"),
            Ok(_) => String::new(),
        }
    };
    assert_eq!(with("network: [\"pypi.org\", \"*.npmjs.org\"]"), "");
    assert_eq!(with("network: [\"github.com\"] untrusted"), "");
    assert_eq!(with("network: none"), "");
    assert!(with("network: [\"*\"]").contains("name the ones the code needs"));
    assert!(with("network: [\"https://pypi.org\"]").contains("write the host alone, `pypi.org`"));
    assert!(with("network: yes").contains("takes the hosts the code may speak to"));

    let tool = |s: &str| {
        let p = Program::parse(&program(s, "")).unwrap();
        let mut all = p.file.tools.iter().flat_map(|e| e.contracts.iter());
        all.find(|c| c.name == "run_shell").unwrap().clone()
    };
    let c = tool("network: [\"pypi.org\"]");
    assert!(c.acts && !c.untrusted);
    assert!(c.describe.contains("no network but these hosts: pypi.org"));
    assert!(tool("network: [\"github.com\"] untrusted").untrusted);
    let c = tool("timeout: 5s");
    assert!(!c.acts && c.describe.contains("has no network."));
}

#[test]
fn a_test_reaches_no_host() {
    if !here() {
        return;
    }
    let src = program("network: [\"pypi.org\"]", "")
        + r#"
test "nothing goes out" {
  run main(script: "curl -sSf https://pypi.org/ 2>&1 || echo stayed")
  expect result.contains("stayed")
}
"#;
    let p = Program::parse(&src).unwrap();
    for t in p.test() {
        assert!(t.failures.is_empty(), "{:?}", t.failures);
    }
}

#[test]
fn a_task_that_reads_what_is_private_and_what_is_from_outside_is_not_given_such_code() {
    let src = |network: &str, approved: &str| {
        format!(
            r#"
use roles {{ owner }}
use tools {{ run_python }}
sandbox {{ {network} }}
type Mail {{ body: Text untrusted, card: Text pii }}
{approved}
agent clerk {{ provider: anthropic  model: "claude-haiku-5-5" }}
workflow main(mail: Mail) -> Text {{
  task sum -> answer: Text {{
    by: clerk
    goal: "What does this mail ask? {{mail.body}} {{mail.card}}"
    tools: [run_python]
    ensure answer != ""
  }}
  return answer
}}
"#
        )
    };
    let why = |network: &str, approved: &str| {
        let said = Program::parse(&src(network, approved)).err();
        said.unwrap_or_default().join("\n")
    };
    let net = "network: [\"pypi.org\"]";
    assert_eq!(why("timeout: 5s", ""), "");
    let with = why(net, "");
    assert!(
        with.contains("`leash.run_python` (it reaches pypi.org)"),
        "{with}"
    );
    // A person who sees each call stands in front of it.
    assert_eq!(why(net, "policy { owner approves leash.run_python }"), "");
}

/// A piece of code does not outlive the engine that ran it: what it does would
/// be done twice, by it and by the run that is taken up again.
#[test]
fn code_ends_with_an_engine_that_is_killed() {
    if !here() {
        return;
    }
    let d = project("killed", &program("root: \"work\"", ""));
    std::fs::create_dir_all(format!("{d}/work")).unwrap();
    let script = "(while true; do echo x >> beside.txt; sleep 0.05; done) &\nwhile true; do echo x >> own.txt; sleep 0.05; done";
    let play = |script: &str| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_leash"));
        c.args(["run", &d, &format!("script={script}"), "--quiet", "yes"]);
        c.stdout(std::process::Stdio::piped());
        c.spawn().unwrap()
    };
    let size = |name: &str| {
        let at = std::path::Path::new(&d).join("work").join(name);
        std::fs::metadata(at).map_or(0, |m| m.len())
    };
    let wait = |what: &dyn Fn() -> bool| {
        (0..400).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(25));
            what()
        })
    };
    let still = |name: &str| {
        let was = size(name);
        std::thread::sleep(std::time::Duration::from_millis(400));
        size(name) == was
    };
    let mut engine = play(script);
    assert!(wait(&|| size("own.txt") > 4 && size("beside.txt") > 4));
    engine.kill().unwrap();
    engine.wait().unwrap();
    // The code itself goes with it.
    assert!(wait(&|| still("own.txt")), "it goes on");
    // What it had begun beside itself goes before the next engine runs any.
    let out = play("echo done").wait_with_output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.contains("done"), "{out}");
    assert!(still("beside.txt"), "what it began goes on");
}
