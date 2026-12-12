//! The servers of open models, built by the engine when the machine has
//! none: llama.cpp's `llama-server`, whisper.cpp's `whisper-server`,
//! stable-diffusion.cpp's `sd-server`.
//!
//! A program names a model and is run; nobody is asked to install
//! anything first. Where the server of the model's kind is not on the
//! machine's path, its sources are fetched from its project, built once
//! with CMake, and the program kept under `~/.cache/spina/servers` (or
//! `SPINA_SERVERS`): the next run finds it there. A server the machine
//! already has is used as it is, and `SPINA_BUILD=off` says never to build.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How one server is built.
pub struct Recipe {
    /// The program, as a `serve` command names it.
    pub program: &'static str,
    /// The project it comes from, as people call it.
    pub project: &'static str,
    /// Its repository: `owner/name` on GitHub.
    pub repo: &'static str,
    /// What CMake is told beside the usual.
    pub flags: &'static [&'static str],
    /// Whether its sources hold other repositories that are fetched too.
    pub nested: bool,
}

pub const RECIPES: [Recipe; 3] = [
    Recipe {
        program: "llama-server",
        project: "llama.cpp",
        repo: "ggml-org/llama.cpp",
        // Models are fetched by the engine, not by the server.
        flags: &["-DLLAMA_CURL=OFF", "-DLLAMA_BUILD_TESTS=OFF"],
        nested: false,
    },
    Recipe {
        program: "whisper-server",
        project: "whisper.cpp",
        repo: "ggml-org/whisper.cpp",
        flags: &["-DWHISPER_BUILD_TESTS=OFF"],
        nested: false,
    },
    Recipe {
        program: "sd-server",
        project: "stable-diffusion.cpp",
        repo: "leejet/stable-diffusion.cpp",
        flags: &[],
        nested: true,
    },
];

/// The recipe for a program, if the engine knows how to build it.
pub fn recipe(program: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|r| r.program == program)
}

/// Where built servers are kept.
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("SPINA_SERVERS").filter(|v| !v.is_empty()) {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .unwrap_or_else(|| std::env::temp_dir().join("spina"));
    home.join(".cache").join("spina").join("servers")
}

/// Where the sources come from: GitHub, or a mirror of it.
fn sources() -> String {
    std::env::var("SPINA_SOURCES_URL")
        .unwrap_or_else(|_| "https://github.com".into())
        .trim_end_matches('/')
        .to_string()
}

/// Whether the engine may build what the machine lacks.
pub fn allowed() -> bool {
    !std::env::var("SPINA_BUILD").is_ok_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "off" | "no" | "0" | "false"
        )
    })
}

fn file_name(program: &str) -> String {
    if cfg!(windows) {
        format!("{program}.exe")
    } else {
        program.to_string()
    }
}

/// The server as the engine built it earlier, if it did.
pub fn built(program: &str) -> Option<PathBuf> {
    let p = dir().join("bin").join(file_name(program));
    p.is_file().then_some(p)
}

/// What the build needs and the machine lacks.
pub fn missing_tools() -> Vec<&'static str> {
    let found = |names: &[&str]| names.iter().any(|n| crate::machine::found(&file_name(n)));
    let mut missing = vec![];
    if !found(&["git"]) {
        missing.push("git");
    }
    if !found(&["cmake"]) {
        missing.push("cmake");
    }
    if !found(&["c++", "g++", "clang++", "cl"]) {
        missing.push("a C++ compiler");
    }
    missing
}

/// How the build's tools are installed here, in a line.
fn install_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "`xcode-select --install`, then `brew install cmake`"
    } else if cfg!(windows) {
        "`winget install Git.Git Kitware.CMake Microsoft.VisualStudio.2022.BuildTools`"
    } else {
        "`sudo apt install git cmake build-essential` (or your system's own)"
    }
}

/// What a person is told when a server is neither there nor buildable.
fn not_there(r: &Recipe, why: &str) -> String {
    format!(
        "`{}` is not on this machine, and {why}. Install {} (its `{}`), or say how to serve the model with `serve: \"... {{model}} ... {{port}}\"`",
        r.program, r.project, r.program
    )
}

/// The server's program: the one built earlier, or built now. Asked only
/// when the machine's path has none.
pub fn server(program: &str) -> Result<PathBuf, String> {
    let Some(r) = recipe(program) else {
        return Err(format!(
            "`{program}` is not on this machine: install it, or say how to serve the model with `serve: \"... {{model}} ... {{port}}\"`"
        ));
    };
    if let Some(p) = built(program) {
        return Ok(p);
    }
    if !allowed() {
        return Err(not_there(r, "`SPINA_BUILD` says not to build it"));
    }
    let missing = missing_tools();
    if !missing.is_empty() {
        return Err(not_there(
            r,
            &format!(
                "the engine cannot build it here without {}: {}",
                missing.join(", "),
                install_hint()
            ),
        ));
    }
    let home = dir();
    // A build that failed is not tried again by the same engine: a task's
    // next attempt would wait the same minutes for the same answer.
    let asked = format!("{}\n{}\n{program}", home.display(), sources());
    if let Some(why) = FAILED.lock().unwrap().get(&asked) {
        return Err(why.clone());
    }
    std::fs::create_dir_all(home.join("bin")).map_err(|e| format!("{}: {e}", home.display()))?;
    // One build at a time, whoever asks: a second run waits for the first.
    let lock = home.join(format!("{program}.lock"));
    let waited = Instant::now();
    let mut said = false;
    loop {
        if let Some(p) = built(program) {
            return Ok(p);
        }
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // A build that died left its lock behind: after an hour
                // without a line in its log, it is taken over.
                let log = home.join(format!("{program}.log"));
                let quiet = [&log, &lock]
                    .iter()
                    .filter_map(|p| p.metadata().ok()?.modified().ok()?.elapsed().ok())
                    .min();
                if quiet.is_none_or(|q| q > Duration::from_secs(3600)) {
                    let _ = std::fs::remove_file(&lock);
                    continue;
                }
                if !said {
                    eprintln!("spina: `{program}` is being built by another run: waiting for it");
                    said = true;
                }
                if waited.elapsed() > Duration::from_secs(2 * 3600) {
                    return Err(format!(
                        "`{program}` was still being built by another run after two hours: see {}",
                        log.display()
                    ));
                }
                std::thread::sleep(Duration::from_secs(2));
            }
            Err(e) => return Err(format!("{}: {e}", lock.display())),
        }
    }
    let made = build(r, &home);
    let _ = std::fs::remove_file(&lock);
    if let Err(why) = &made {
        FAILED.lock().unwrap().insert(asked, why.clone());
    }
    made
}

/// The builds that failed since this engine began, by where and what.
static FAILED: std::sync::Mutex<std::collections::BTreeMap<String, String>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The last lines of a build's log, for whoever has to read why it failed.
fn tail(log: &Path) -> String {
    let text = std::fs::read(log)
        .map(|b| String::from_utf8_lossy(&b).to_string())
        .unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(15)..].join("\n  ")
}

/// One step of a build, its words written to the log. A line now and then
/// says it is still going: a build takes minutes, and says nothing.
fn step(
    r: &Recipe,
    what: &str,
    cmd: &mut Command,
    log: &Path,
    began: Instant,
) -> Result<(), String> {
    use std::io::Write;
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("{}: {e}", log.display()))?;
    let _ = writeln!(out, "\n$ {cmd:?}");
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("{what}: {e}"))?;
    let mut told = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None => std::thread::sleep(Duration::from_millis(200)),
        }
        if told.elapsed() >= Duration::from_secs(60) {
            told = Instant::now();
            eprintln!(
                "spina: still building `{}` ({} min)",
                r.program,
                began.elapsed().as_secs() / 60
            );
        }
    };
    if status.success() {
        return Ok(());
    }
    Err(format!(
        "`{}` could not be built: {what} failed. The end of {}:\n  {}",
        r.program,
        log.display(),
        tail(log)
    ))
}

/// The built program, wherever the build system of the day puts it.
fn find(build: &Path, name: &str) -> Option<PathBuf> {
    for at in ["bin", "bin/Release", "Release", ""] {
        let p = build.join(at).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut stack = vec![build.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(p),
                Ok(t) if t.is_file() && e.file_name().to_string_lossy() == name => return Some(p),
                _ => {}
            }
        }
    }
    None
}

fn build(r: &Recipe, home: &Path) -> Result<PathBuf, String> {
    let began = Instant::now();
    let url = format!("{}/{}", sources(), r.repo);
    let log = home.join(format!("{}.log", r.program));
    let _ = std::fs::remove_file(&log);
    eprintln!(
        "spina: `{}` is not on this machine: building it from {} ({url}), once. This takes minutes (the image server, up to a quarter of an hour); its log is {}",
        r.program,
        r.project,
        log.display()
    );
    let src = home.join("src").join(r.program);
    let _ = std::fs::remove_dir_all(&src);
    std::fs::create_dir_all(src.parent().unwrap()).map_err(|e| e.to_string())?;
    // The sources as they are today, without their history. Run from a
    // folder of the engine's own: git reads an address as a path first, and
    // nothing there is named like one. Large files kept beside the sources
    // (test recordings, sample models) are not part of the build.
    let mut clone = Command::new("git");
    clone
        .current_dir(src.parent().unwrap())
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["clone", "--depth", "1"]);
    if r.nested {
        clone.args(["--recurse-submodules", "--shallow-submodules"]);
    }
    clone.arg(&url).arg(&src);
    step(r, "fetching its sources", &mut clone, &log, began)?;
    let commit = Command::new("git")
        .arg("-C")
        .arg(&src)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let out = src.join("build");
    // One program that needs nothing beside it: its libraries are in it.
    let mut configure = Command::new("cmake");
    configure
        .arg("-S")
        .arg(&src)
        .arg("-B")
        .arg(&out)
        .args(["-DCMAKE_BUILD_TYPE=Release", "-DBUILD_SHARED_LIBS=OFF"])
        .args(r.flags);
    step(r, "preparing the build", &mut configure, &log, began)?;
    let jobs = std::thread::available_parallelism().map_or(2, |n| n.get());
    let mut make = Command::new("cmake");
    make.arg("--build")
        .arg(&out)
        .args(["--config", "Release", "--target", r.program, "-j"])
        .arg(jobs.to_string());
    step(r, "compiling", &mut make, &log, began)?;
    let name = file_name(r.program);
    let Some(made) = find(&out, &name) else {
        return Err(format!(
            "`{}` was built, and no `{name}` came of it: see {}",
            r.program,
            log.display()
        ));
    };
    // Put in place whole: a run that looks while it is written finds none.
    let place = home.join("bin").join(&name);
    let part = home
        .join("bin")
        .join(format!("{name}.part-{}", std::process::id()));
    std::fs::copy(&made, &part).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, &place).map_err(|e| format!("{}: {e}", place.display()))?;
    // What it was built from, for whoever asks later.
    let _ = std::fs::write(
        home.join("bin").join(format!("{}.txt", r.program)),
        format!("{url}\n{commit}\n"),
    );
    let _ = std::fs::remove_dir_all(&src);
    let took = began.elapsed().as_secs();
    eprintln!(
        "spina: `{}` built in {} min {} s, kept at {}",
        r.program,
        took / 60,
        took % 60,
        place.display()
    );
    Ok(place)
}

/// What a built server was built from: where, and which commit.
pub fn origin(program: &str) -> Option<(String, String)> {
    let text = std::fs::read_to_string(dir().join("bin").join(format!("{program}.txt"))).ok()?;
    let mut lines = text.lines();
    Some((
        lines.next()?.to_string(),
        lines.next().unwrap_or("").to_string(),
    ))
}

/// The program a `serve` command begins with, as it is found here: on the
/// machine's path, at the path the command gives, or built by the engine.
/// `Ok(None)` when the command's own word is the one to run.
pub fn resolve(program: &str) -> Result<Option<PathBuf>, String> {
    if program.contains('/') || crate::machine::found(&file_name(program)) {
        return Ok(None);
    }
    server(program).map(Some)
}

/// Where a server stands on this machine, in words, without building it.
pub fn state(program: &str) -> String {
    if program.contains('/') || crate::machine::found(&file_name(program)) {
        return "on this machine".into();
    }
    if let Some(p) = built(program) {
        return format!("built by the engine ({})", p.display());
    }
    if recipe(program).is_none() {
        return "NOT on this machine".into();
    }
    if !allowed() {
        return "NOT on this machine, and `SPINA_BUILD` says not to build it".into();
    }
    match missing_tools().as_slice() {
        [] => "not on this machine: the engine builds it at the first run (minutes, once)".into(),
        missing => format!(
            "NOT on this machine, and the engine cannot build it without {}: {}",
            missing.join(", "),
            install_hint()
        ),
    }
}
