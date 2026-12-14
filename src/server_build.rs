//! The servers of open models, built by the engine when the machine has
//! none: llama.cpp's `llama-server`, whisper.cpp's `whisper-server`,
//! stable-diffusion.cpp's `sd-server`.
//!
//! A program names a model and is run; nobody is asked to install
//! anything first. Where the server of the model's kind is not on the
//! machine's path, its sources are fetched from its project at the version
//! written here, built once with CMake, and the program kept under
//! `~/.cache/leash/servers` (or `LEASH_SERVERS`): the next run finds it
//! there. What the build itself needs and the machine lacks (CMake, a
//! compiler) the engine fetches too (`tools.rs`). A graphics card the
//! machine can build for is built for, and the processor is the fallback.
//! A server the machine already has is used as it is, and `LEASH_BUILD=off`
//! says never to build.

use crate::tools;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A repository a server's sources hold inside their own.
pub struct Nested {
    /// Where it sits in the sources.
    pub path: &'static str,
    pub repo: &'static str,
    /// The commit the server's version takes it at.
    pub commit: &'static str,
    /// The digest of its sources as an archive lays them out (`tree_digest`),
    /// for a machine without git, which cannot check a commit's hash: the
    /// archive is held to it. Empty while none has been taken.
    pub tree: &'static str,
}

/// How one server is built.
pub struct Recipe {
    /// The program, as a `serve` command names it.
    pub program: &'static str,
    /// The project it comes from, as people call it.
    pub project: &'static str,
    /// Its repository: `owner/name` on GitHub.
    pub repo: &'static str,
    /// The version built: the commit this engine was run with.
    pub commit: &'static str,
    /// The digest of its sources as an archive lays them out; see `Nested`.
    pub tree: &'static str,
    /// What CMake is told beside the usual.
    pub flags: &'static [&'static str],
    /// The repositories inside its own that the build needs.
    pub nested: &'static [Nested],
    /// What CMake is told to build for a graphics card, by kind.
    pub cuda: &'static [&'static str],
    pub vulkan: &'static [&'static str],
    pub metal: &'static [&'static str],
}

pub const RECIPES: [Recipe; 3] = [
    Recipe {
        program: "llama-server",
        project: "llama.cpp",
        repo: "ggml-org/llama.cpp",
        commit: "a96a04da020c5ca9bc881d9752d67d409436295a",
        tree: "",
        // A server for the engine alone, on this machine: no page to chat
        // on (the build would fetch one), no TLS, nothing but the server.
        flags: &[
            "-DLLAMA_BUILD_TESTS=OFF",
            "-DLLAMA_BUILD_EXAMPLES=OFF",
            "-DLLAMA_USE_PREBUILT_UI=OFF",
            "-DLLAMA_OPENSSL=OFF",
        ],
        nested: &[],
        cuda: &["-DGGML_CUDA=ON"],
        vulkan: &["-DGGML_VULKAN=ON"],
        // On by default where there is Metal.
        metal: &[],
    },
    Recipe {
        program: "whisper-server",
        project: "whisper.cpp",
        repo: "ggml-org/whisper.cpp",
        commit: "c331e9ca30b539cb5104150cabd654b6d6cd011c",
        tree: "",
        flags: &["-DWHISPER_BUILD_TESTS=OFF"],
        nested: &[],
        cuda: &["-DGGML_CUDA=ON"],
        vulkan: &["-DGGML_VULKAN=ON"],
        metal: &[],
    },
    Recipe {
        program: "sd-server",
        project: "stable-diffusion.cpp",
        repo: "leejet/stable-diffusion.cpp",
        commit: "da52b0f2ccd6310d0466acc3add1402bdde4d3ed",
        tree: "",
        // No page to draw on, no WebP or WebM beside PNG, no TLS: of the
        // repositories inside its own, only the one it computes with.
        flags: &[
            "-DSD_SERVER_BUILD_FRONTEND=OFF",
            "-DSD_WEBP=OFF",
            "-DSD_WEBM=OFF",
            "-DSD_OPENSSL=OFF",
        ],
        nested: &[Nested {
            path: "ggml",
            repo: "leejet/ggml",
            commit: "5db9ef67837ac4595b7d1470ef8070bf6c69b0f3",
            tree: "",
        }],
        cuda: &["-DSD_CUDA=ON"],
        vulkan: &["-DSD_VULKAN=ON"],
        metal: &["-DSD_METAL=ON"],
    },
];

/// The recipe for a program, if the engine knows how to build it.
pub fn recipe(program: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|r| r.program == program)
}

/// Where built servers are kept.
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("LEASH_SERVERS").filter(|v| !v.is_empty()) {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .unwrap_or_else(|| std::env::temp_dir().join("leash"));
    home.join(".cache").join("leash").join("servers")
}

/// Where the sources come from: GitHub, or a mirror of it.
fn sources() -> String {
    std::env::var("LEASH_SOURCES_URL")
        .unwrap_or_else(|_| "https://github.com".into())
        .trim_end_matches('/')
        .to_string()
}

fn setting(name: &str) -> String {
    std::env::var(name)
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether the engine may build what the machine lacks.
pub fn allowed() -> bool {
    !matches!(
        setting("LEASH_BUILD").as_str(),
        "off" | "no" | "0" | "false"
    )
}

/// Whether the sources of the day are built, not the version written here.
fn latest() -> bool {
    setting("LEASH_BUILD") == "latest"
}

fn file_name(program: &str) -> String {
    if cfg!(windows) {
        format!("{program}.exe")
    } else {
        program.to_string()
    }
}

fn found(names: &[&str]) -> bool {
    names.iter().any(|n| crate::machine::found(&file_name(n)))
}

/// The server as the engine built it earlier, if it did, and if this
/// processor has all it was built to use: a folder carried to another
/// machine (a volume, a shared home) is built again there, not run to die.
pub fn built(program: &str) -> Option<PathBuf> {
    let p = dir().join("bin").join(file_name(program));
    (p.is_file() && lacking(program).is_empty()).then_some(p)
}

/// What a server built earlier uses that this processor has not.
fn lacking(program: &str) -> Vec<String> {
    let text = std::fs::read_to_string(dir().join("bin").join(format!("{program}.txt")))
        .unwrap_or_default();
    let has = cpu();
    text.lines()
        .nth(4)
        .unwrap_or("")
        .split_whitespace()
        .filter(|f| !has.contains(f))
        .map(String::from)
        .collect()
}

/// The features of this processor that a build may use, by the names the
/// servers' compute library gives them: asked of the processor as the
/// system lets it be used, not guessed from its model. A compiler told to
/// build "for this machine" guesses, and on a virtual machine or with an
/// older compiler guesses wrong: the server then dies at its first
/// computation.
pub fn cpu() -> Vec<&'static str> {
    #[allow(unused_mut)]
    let mut has: Vec<&'static str> = vec![];
    #[cfg(target_arch = "x86_64")]
    {
        let all = [
            ("SSE42", std::arch::is_x86_feature_detected!("sse4.2")),
            ("AVX", std::arch::is_x86_feature_detected!("avx")),
            ("AVX2", std::arch::is_x86_feature_detected!("avx2")),
            ("BMI2", std::arch::is_x86_feature_detected!("bmi2")),
            ("FMA", std::arch::is_x86_feature_detected!("fma")),
            ("F16C", std::arch::is_x86_feature_detected!("f16c")),
        ];
        has.extend(
            all.iter()
                .filter(|(_, there)| *there)
                .map(|(name, _)| *name),
        );
        let wide = std::arch::is_x86_feature_detected!("avx512f")
            && std::arch::is_x86_feature_detected!("avx512cd")
            && std::arch::is_x86_feature_detected!("avx512vl")
            && std::arch::is_x86_feature_detected!("avx512dq")
            && std::arch::is_x86_feature_detected!("avx512bw");
        if wide {
            has.push("AVX512");
            if std::arch::is_x86_feature_detected!("avx512vbmi") {
                has.push("AVX512_VBMI");
            }
            if std::arch::is_x86_feature_detected!("avx512vnni") {
                has.push("AVX512_VNNI");
            }
            if std::arch::is_x86_feature_detected!("avx512bf16") {
                has.push("AVX512_BF16");
            }
        }
    }
    has
}

/// Every feature a build can be told of on this kind of processor.
const CPU_FEATURES: [&str; 10] = [
    "SSE42",
    "AVX",
    "AVX2",
    "BMI2",
    "FMA",
    "F16C",
    "AVX512",
    "AVX512_VBMI",
    "AVX512_VNNI",
    "AVX512_BF16",
];

/// What CMake is told of the processor: each feature it has, each it has
/// not, and never to find out by itself.
fn cpu_flags() -> Vec<String> {
    if !cfg!(target_arch = "x86_64") {
        // Elsewhere the compiler's own reading of the machine is sound.
        return vec![];
    }
    let has = cpu();
    let mut flags = vec!["-DGGML_NATIVE=OFF".to_string()];
    for f in CPU_FEATURES {
        flags.push(format!(
            "-DGGML_{f}={}",
            if has.contains(&f) { "ON" } else { "OFF" }
        ));
    }
    flags
}

/// What a build is made for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gpu {
    /// The processor alone.
    None,
    Cuda,
    Vulkan,
    Metal,
}

impl Gpu {
    pub fn word(self) -> &'static str {
        match self {
            Gpu::None => "the processor",
            Gpu::Cuda => "cuda",
            Gpu::Vulkan => "vulkan",
            Gpu::Metal => "metal",
        }
    }
}

/// The graphics card a build can be made for on this machine: the one
/// `LEASH_GPU` names (`off` for none), else the one whose own build tools
/// are here. A card without its tools is not built for: the build would
/// fail, and the processor is what it falls back to anyway.
pub fn gpu() -> Gpu {
    match setting("LEASH_GPU").as_str() {
        "off" | "no" | "0" | "false" | "cpu" | "none" => return Gpu::None,
        "cuda" => return Gpu::Cuda,
        "vulkan" => return Gpu::Vulkan,
        "metal" => return Gpu::Metal,
        _ => {}
    }
    if cfg!(target_os = "macos") {
        // Metal comes with the system on Apple's own processors.
        return if cfg!(target_arch = "aarch64") {
            Gpu::Metal
        } else {
            Gpu::None
        };
    }
    // An NVIDIA card with its toolkit.
    if found(&["nvidia-smi"]) && found(&["nvcc"]) {
        return Gpu::Cuda;
    }
    // Any card with a Vulkan driver, and the kit that compiles its shaders.
    if found(&["glslc"]) && (std::env::var_os("VULKAN_SDK").is_some() || found(&["vulkaninfo"])) {
        return Gpu::Vulkan;
    }
    Gpu::None
}

/// The AWS Inferentia or Trainium devices of this machine (`/dev/neuron0`,
/// …): none of the servers built here can use them. llama.cpp runs on
/// such a machine's processor alone; the accelerator is reached through
/// AWS's Neuron SDK and a server of its own (vLLM for Neuron), which an
/// agent names by its address.
pub fn neuron_devices() -> usize {
    std::fs::read_dir("/dev")
        .map(|d| {
            d.flatten()
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    name.strip_prefix("neuron")
                        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
                })
                .count()
        })
        .unwrap_or(0)
}

/// Whether the machine has a C++ compiler and something to drive it.
fn compiler_here() -> bool {
    if cfg!(target_os = "macos") {
        // `c++` is always there on a Mac, and only asks for the tools to
        // be installed when they are not: ask where they are instead.
        return Command::new("xcode-select")
            .arg("-p")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    }
    if cfg!(windows) {
        // Visual Studio is found by CMake wherever it is; anything else
        // must be on the path with Ninja.
        let vs = std::env::var_os("ProgramFiles(x86)").is_some_and(|p| {
            Path::new(&p)
                .join("Microsoft Visual Studio/Installer/vswhere.exe")
                .is_file()
        });
        return vs || (found(&["g++", "clang++"]) && found(&["ninja"]));
    }
    found(&["c++", "g++", "clang++"]) && found(&["make", "ninja"])
}

/// Which tools a build uses: `LEASH_TOOLS=machine` for the machine's own
/// and nothing else, `own` for the engine's whatever the machine has.
fn tools_wanted() -> String {
    setting("LEASH_TOOLS")
}

/// What the build would have to fetch first, by name: empty when the
/// machine has all it needs.
pub fn missing_tools() -> Vec<&'static str> {
    let mut missing = vec![];
    let own = tools_wanted() == "own";
    if !found(&["cmake"]) {
        missing.push("cmake");
    }
    if own || !compiler_here() {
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
    make(r)
}

/// A server built again, from the version this engine names (or the
/// sources of the day under `LEASH_BUILD=latest`), in place of the one
/// built earlier. The old one serves until the new one is whole.
pub fn rebuild(program: &str) -> Result<PathBuf, String> {
    let r = recipe(program).ok_or(format!(
        "`{program}` is not a server the engine builds: it builds {}",
        RECIPES.map(|r| r.program).join(", ")
    ))?;
    make(r)
}

/// Builds a recipe, whatever was built earlier: one build at a time
/// across runs, a failure remembered by this engine.
pub fn make(r: &Recipe) -> Result<PathBuf, String> {
    let program = r.program;
    if !allowed() {
        return Err(not_there(r, "`LEASH_BUILD` says not to build it"));
    }
    if tools_wanted() == "machine" {
        let missing = missing_tools();
        if !missing.is_empty() {
            return Err(not_there(
                r,
                &format!(
                    "`LEASH_TOOLS` says to build with the machine's own tools, which lack {}: {}",
                    missing.join(", "),
                    install_hint()
                ),
            ));
        }
    }
    let home = dir();
    // A build that failed is not tried again by the same engine: a task's
    // next attempt would wait the same minutes for the same answer.
    let asked = format!("{}\n{}\n{program}\n{}", home.display(), sources(), r.commit);
    if let Some(why) = FAILED.lock().unwrap().get(&asked) {
        return Err(why.clone());
    }
    std::fs::create_dir_all(home.join("bin")).map_err(|e| format!("{}: {e}", home.display()))?;
    // One build at a time, whoever asks: a second run waits for the first.
    let lock = home.join(format!("{program}.lock"));
    let before = stamp(&home, program);
    let waited = Instant::now();
    let mut said = false;
    loop {
        // Built by the run this one waited for.
        if said && stamp(&home, program) != before {
            if let Some(p) = built(program) {
                return Ok(p);
            }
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
                    eprintln!("leash: `{program}` is being built by another run: waiting for it");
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

/// When the built program was last put in place, to tell a new one.
fn stamp(home: &Path, program: &str) -> Option<std::time::SystemTime> {
    home.join("bin")
        .join(file_name(program))
        .metadata()
        .ok()?
        .modified()
        .ok()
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

fn note(log: &Path, line: &str) {
    use std::io::Write;
    if let Ok(mut out) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
    {
        let _ = writeln!(out, "{line}");
    }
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
        .map_err(|e| format!("`{}` could not be built: {what}: {e}", r.program))?;
    let mut told = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None => std::thread::sleep(Duration::from_millis(200)),
        }
        if told.elapsed() >= Duration::from_secs(60) {
            told = Instant::now();
            eprintln!(
                "leash: still building `{}` ({} min)",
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

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    // Run from a folder of the engine's own: git reads an address as a
    // path first, and nothing there is named like one. Large files kept
    // beside the sources (recordings, sample models) are not the build's.
    c.current_dir(dir)
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    c
}

/// Whether sources are fetched with git: where the machine has it, unless
/// `LEASH_GIT=off` says to take archives (a network that lets only those
/// through).
fn git_here() -> bool {
    found(&["git"]) && !matches!(setting("LEASH_GIT").as_str(), "off" | "no" | "0" | "false")
}

/// One repository at one commit, without its history, by git.
fn checkout(
    r: &Recipe,
    url: &str,
    commit: Option<&str>,
    into: &Path,
    log: &Path,
    began: Instant,
) -> Result<(), String> {
    std::fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
    let what = "fetching its sources";
    match commit {
        None => {
            let _ = std::fs::remove_dir(into);
            let parent = into.parent().unwrap();
            let mut clone = git(parent);
            clone.args(["clone", "--depth", "1"]).arg(url).arg(into);
            step(r, what, &mut clone, log, began)
        }
        Some(commit) => {
            step(r, what, git(into).args(["init", "-q"]), log, began)?;
            step(
                r,
                what,
                git(into).args(["fetch", "-q", "--depth", "1", url, commit]),
                log,
                began,
            )?;
            step(
                r,
                what,
                git(into).args([
                    "-c",
                    "advice.detachedHead=false",
                    "checkout",
                    "-q",
                    "FETCH_HEAD",
                ]),
                log,
                began,
            )
        }
    }
}

/// One repository at one commit, as the archive its host makes of it: for
/// a machine without git.
fn archive(url: &str, commit: &str, tree: &str, into: &Path, log: &Path) -> Result<(), String> {
    let from = format!("{url}/archive/{commit}.tar.gz");
    note(log, &format!("\n$ fetch {from}"));
    let file = into.with_extension("tar.gz");
    let fetched = tools::download(&from, &file, "its sources");
    let laid = fetched.and_then(|_| {
        // What a host's archive says it is: the commit it was made from.
        // With no digest pinned for the sources, that is all there is to
        // hold them to.
        if tree.is_empty() {
            match archive_commit(&file) {
                Some(c) if c == commit => {}
                Some(c) => {
                    return Err(format!(
                        "{from}: the archive is of commit {c}, not of {commit}: nothing of it was unpacked or built"
                    ))
                }
                None => {
                    return Err(format!(
                        "{from}: the archive does not say which commit it is of, so it cannot be told from another: nothing of it was unpacked or built (build with git, which checks the commit itself)"
                    ))
                }
            }
        }
        let part = into.with_extension("part");
        let _ = std::fs::remove_dir_all(&part);
        let open = std::fs::File::open(&file).map_err(|e| e.to_string())?;
        tar::Archive::new(flate2::read::GzDecoder::new(open))
            .unpack(&part)
            .map_err(|e| format!("{from}: {e}"))?;
        // An archive holds one folder, named after the repository.
        let top: Vec<PathBuf> = std::fs::read_dir(&part)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        let [top] = top.as_slice() else {
            return Err(format!("{from}: not the archive of one repository"));
        };
        if !tree.is_empty() {
            let got = tree_digest(top)?;
            if got != tree {
                let _ = std::fs::remove_dir_all(&part);
                return Err(format!(
                    "{from}: the sources are not the ones the engine knows: their digest is {got}, not {tree}. Nothing of them was built"
                ));
            }
        }
        let _ = std::fs::remove_dir_all(into);
        std::fs::rename(top, into).map_err(|e| format!("{}: {e}", into.display()))?;
        let _ = std::fs::remove_dir_all(&part);
        Ok(())
    });
    let _ = std::fs::remove_file(&file);
    laid.inspect_err(|why| note(log, why))
}

/// The commit a host's archive says it was made from: the `comment` of its
/// pax global header, which `git archive` writes and GitHub's archives carry.
fn archive_commit(file: &Path) -> Option<String> {
    let open = std::fs::File::open(file).ok()?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(open));
    let mut entries = archive.entries().ok()?;
    let mut first = entries.next()?.ok()?;
    if first.header().entry_type() != tar::EntryType::XGlobalHeader {
        return None;
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut first, &mut text).ok()?;
    // Records of the form `<length> <key>=<value>\n`.
    text.lines()
        .filter_map(|l| l.split_once(' ').map(|(_, kv)| kv))
        .find_map(|kv| kv.strip_prefix("comment="))
        .map(|c| c.trim().to_string())
        .filter(|c| c.len() >= 40 && c.chars().all(|x| x.is_ascii_hexdigit()))
}

/// What a folder of sources comes to, as one checksum: the SHA-256 of each
/// file, with its path, in the order of the paths, and the SHA-256 of that
/// list (Go's `h1:` for a module, without the prefix). The same files give
/// the same digest wherever and however they were fetched.
pub fn tree_digest(dir: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, String)>) -> Result<(), String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .flatten()
            .collect();
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let name = e.file_name().to_string_lossy().to_string();
            let path = e.path();
            let rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let t = e.file_type().map_err(|e| e.to_string())?;
            if t.is_dir() {
                walk(&path, &rel, out)?;
            } else if t.is_symlink() {
                let to = std::fs::read_link(&path).map_err(|e| e.to_string())?;
                let sum = Sha256::digest(format!("-> {}", to.display()).as_bytes());
                out.push((rel, format!("{sum:x}")));
            } else {
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                out.push((rel, format!("{:x}", Sha256::digest(&bytes))));
            }
        }
        Ok(())
    }
    let mut files = vec![];
    walk(dir, "", &mut files)?;
    let mut list = String::new();
    for (path, sum) in files {
        list.push_str(&format!("{sum}  {path}\n"));
    }
    Ok(format!("{:x}", Sha256::digest(list.as_bytes())))
}

/// The sources of a recipe laid out under `src`: the version written here,
/// or the day's. Answers the commit they are at.
fn fetch_sources(r: &Recipe, src: &Path, log: &Path, began: Instant) -> Result<String, String> {
    let url = format!("{}/{}", sources(), r.repo);
    let failed = |why: String| {
        if why.contains("could not be built") {
            why
        } else {
            format!(
                "`{}` could not be built: fetching its sources failed: {why}",
                r.program
            )
        }
    };
    if !git_here() {
        if latest() {
            return Err(failed(
                "the sources of the day (`LEASH_BUILD=latest`) are fetched with git, which this machine lacks".into(),
            ));
        }
        archive(&url, r.commit, r.tree, src, log).map_err(failed)?;
        for n in r.nested {
            let at = src.join(n.path);
            archive(
                &format!("{}/{}", sources(), n.repo),
                n.commit,
                n.tree,
                &at,
                log,
            )
            .map_err(failed)?;
        }
        return Ok(r.commit.to_string());
    }
    let pinned = (!latest()).then_some(r.commit);
    checkout(r, &url, pinned, src, log, began)?;
    let rev = |what: &str| -> Option<String> {
        let o = git(src)
            .args(["rev-parse", "-q", "--verify", what])
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        (o.status.success() && !s.is_empty()).then_some(s)
    };
    let commit = rev("HEAD").unwrap_or_default();
    // Fetched by its hash, a commit is the commit: git checks what came
    // against it. Said again here, so that what is built is what was named.
    if pinned.is_some_and(|c| c != commit) {
        return Err(format!(
            "`{}` could not be built: its sources are at commit {commit}, not at {}, which the engine names: nothing of them was built",
            r.program, r.commit
        ));
    }
    for n in r.nested {
        // The commit the sources themselves name for it, when they do.
        let named = rev(&format!("HEAD:{}", n.path)).filter(|c| c.len() >= 40);
        let at = named.or(pinned.map(|_| n.commit.to_string()));
        let into = src.join(n.path);
        let _ = std::fs::remove_dir_all(&into);
        checkout(
            r,
            &format!("{}/{}", sources(), n.repo),
            at.as_deref(),
            &into,
            log,
            began,
        )?;
        if let Some(want) = at.as_deref() {
            let got = git(&into)
                .args(["rev-parse", "-q", "--verify", "HEAD"])
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default();
            if got != want {
                return Err(format!(
                    "`{}` could not be built: `{}` is at commit {got}, not at {want}: nothing of it was built",
                    r.program, n.path
                ));
            }
        }
    }
    Ok(commit)
}

/// The tools of one build: CMake, and what it is told about the compiler.
struct Chain {
    cmake: PathBuf,
    args: Vec<String>,
    /// Whether the compiler is the engine's own, not the machine's.
    own: bool,
}

/// The machine's tools where it has them, the engine's own where it does
/// not: fetched once, and kept beside the servers.
fn chain(home: &Path) -> Result<Chain, String> {
    let wanted = tools_wanted();
    let own = wanted == "own" || (wanted != "machine" && !compiler_here());
    let cmake = if found(&["cmake"]) && wanted != "own" {
        PathBuf::from("cmake")
    } else {
        tools::CMAKE.get(home)?
    };
    if !own {
        return Ok(Chain {
            cmake,
            args: vec![],
            own,
        });
    }
    let ninja = tools::NINJA.get(home)?;
    let zig = tools::ZIG.get(home)?;
    let zig = zig.to_string_lossy().replace('\\', "/");
    let mut args = vec![
        "-G".to_string(),
        "Ninja".to_string(),
        format!(
            "-DCMAKE_MAKE_PROGRAM={}",
            ninja.to_string_lossy().replace('\\', "/")
        ),
        // One program is the C compiler, the C++ compiler and the
        // archiver, by its first word.
        format!("-DCMAKE_C_COMPILER={zig}"),
        "-DCMAKE_C_COMPILER_ARG1=cc".to_string(),
        format!("-DCMAKE_CXX_COMPILER={zig}"),
        "-DCMAKE_CXX_COMPILER_ARG1=c++".to_string(),
        format!("-DCMAKE_AR={zig}"),
        format!("-DCMAKE_RANLIB={zig}"),
        // This compiler writes what a debugger reads unless told not to:
        // a server ten times the size (390 MB for the image one).
        "-DCMAKE_C_FLAGS=-g0".to_string(),
        "-DCMAKE_CXX_FLAGS=-g0".to_string(),
        "-DCMAKE_EXE_LINKER_FLAGS=-s".to_string(),
    ];
    for lang in ["C", "CXX"] {
        args.push(format!(
            "-DCMAKE_{lang}_ARCHIVE_CREATE=<CMAKE_AR> ar qc <TARGET> <LINK_FLAGS> <OBJECTS>"
        ));
        args.push(format!(
            "-DCMAKE_{lang}_ARCHIVE_APPEND=<CMAKE_AR> ar q <TARGET> <LINK_FLAGS> <OBJECTS>"
        ));
        args.push(format!(
            "-DCMAKE_{lang}_ARCHIVE_FINISH=<CMAKE_AR> ranlib <TARGET>"
        ));
    }
    if cfg!(target_os = "macos") {
        // Without Apple's own tools there are none of its libraries.
        args.push("-DGGML_METAL=OFF".to_string());
        args.push("-DGGML_ACCELERATE=OFF".to_string());
    }
    Ok(Chain { cmake, args, own })
}

/// Configures and compiles the sources for one kind of machine.
fn compile(
    r: &Recipe,
    tools: &Chain,
    gpu: Gpu,
    src: &Path,
    out: &Path,
    log: &Path,
    began: Instant,
) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(out);
    // One program that needs nothing beside it: its libraries are in it.
    let mut configure = Command::new(&tools.cmake);
    configure
        .arg("-S")
        .arg(src)
        .arg("-B")
        .arg(out)
        .args(["-DCMAKE_BUILD_TYPE=Release", "-DBUILD_SHARED_LIBS=OFF"])
        .args(cpu_flags())
        .args(&tools.args)
        .args(r.flags)
        .args(match gpu {
            Gpu::None => &[][..],
            Gpu::Cuda => r.cuda,
            Gpu::Vulkan => r.vulkan,
            Gpu::Metal => r.metal,
        });
    step(r, "preparing the build", &mut configure, log, began)?;
    let jobs = std::thread::available_parallelism().map_or(2, |n| n.get());
    let mut make = Command::new(&tools.cmake);
    make.arg("--build")
        .arg(out)
        .args(["--config", "Release", "--target", r.program, "-j"])
        .arg(jobs.to_string());
    step(r, "compiling", &mut make, log, began)
}

fn build(r: &Recipe, home: &Path) -> Result<PathBuf, String> {
    let began = Instant::now();
    let _busy = crate::hub::Busy::start(format!(
        "building `{}` (runs the local model), once: this takes minutes",
        r.program
    ));
    let url = format!("{}/{}", sources(), r.repo);
    let log = home.join(format!("{}.log", r.program));
    let _ = std::fs::remove_file(&log);
    eprintln!(
        "leash: `{}` is not on this machine: building it from {} ({url}), once. This takes minutes (the image server, up to a quarter of an hour); its log is {}",
        r.program,
        r.project,
        log.display()
    );
    let tools = chain(home).map_err(|why| {
        not_there(
            r,
            &format!("the engine could not get what it needs to build it: {why}"),
        )
    })?;
    let src = home.join("src").join(r.program);
    let _ = std::fs::remove_dir_all(&src);
    std::fs::create_dir_all(src.parent().unwrap()).map_err(|e| e.to_string())?;
    let commit = fetch_sources(r, &src, &log, began)?;
    let out = src.join("build");
    // For the graphics card when the machine can build for one, and the
    // engine's own compiler cannot: it knows none of their libraries.
    let mut gpu = if tools.own { Gpu::None } else { gpu() };
    if gpu != Gpu::None {
        eprintln!("leash: building `{}` for {}", r.program, gpu.word());
        if let Err(why) = compile(r, &tools, gpu, &src, &out, &log, began) {
            eprintln!(
                "leash: `{}` could not be built for {}: building it for the processor instead (the log says why)",
                r.program,
                gpu.word()
            );
            note(&log, &format!("\n{why}\n\nfor the processor instead:"));
            gpu = Gpu::None;
            compile(r, &tools, gpu, &src, &out, &log, began)?;
        }
    } else {
        compile(r, &tools, gpu, &src, &out, &log, began)?;
    }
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
    // What it was built from and for, for whoever asks later.
    let _ = std::fs::write(
        home.join("bin").join(format!("{}.txt", r.program)),
        format!(
            "{url}\n{commit}\n{}\n{}\n{}\n",
            if gpu == Gpu::None { "cpu" } else { gpu.word() },
            if tools.own {
                "own tools"
            } else {
                "machine's tools"
            },
            cpu().join(" ")
        ),
    );
    let _ = std::fs::remove_dir_all(&src);
    let took = began.elapsed().as_secs();
    eprintln!(
        "leash: `{}` built in {} min {} s, kept at {}",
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

/// What a built server was built for: `cpu`, `cuda`, `vulkan`, `metal`.
pub fn built_for(program: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir().join("bin").join(format!("{program}.txt"))).ok()?;
    text.lines().nth(2).map(String::from)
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
        let mut said = format!("built by the engine ({}", p.display());
        if let Some((_, commit)) = origin(program) {
            let short = &commit[..commit.len().min(7)];
            let for_ = match built_for(program).as_deref() {
                None | Some("cpu") => "the processor".to_string(),
                Some(card) => card.to_string(),
            };
            said.push_str(&format!("; version {short}, for {for_}"));
            if let Some(r) = recipe(program).filter(|r| r.commit != commit) {
                said.push_str(&format!(
                    "; this engine builds {}: `leash prepare <program> --rebuild yes` for that one",
                    &r.commit[..7]
                ));
            }
        }
        said.push(')');
        return said;
    }
    if recipe(program).is_none() {
        return "NOT on this machine".into();
    }
    if !allowed() {
        return "NOT on this machine, and `LEASH_BUILD` says not to build it".into();
    }
    let missing = missing_tools();
    let other = lacking(program);
    if !other.is_empty() && dir().join("bin").join(file_name(program)).is_file() {
        return format!(
            "built by the engine for another processor (it uses {}, which this one has not): the engine builds it again at the first run (minutes, once)",
            other.join(", ")
        );
    }
    if missing.is_empty() {
        return "not on this machine: the engine builds it at the first run (minutes, once)".into();
    }
    if tools_wanted() == "machine" {
        return format!(
            "NOT on this machine, and `LEASH_TOOLS` says to build with the machine's own tools, which lack {}: {}",
            missing.join(", "),
            install_hint()
        );
    }
    format!(
        "not on this machine: the engine fetches {} and builds it at the first run (minutes, once)",
        missing.join(" and ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("leash-sb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A `.tar.gz` as GitHub makes one: a pax global header naming the
    /// commit, then one folder holding the files.
    fn archive_of(dir: &Path, comment: Option<&str>) -> PathBuf {
        let file = dir.join("a.tar.gz");
        let gz = flate2::write::GzEncoder::new(
            std::fs::File::create(&file).unwrap(),
            flate2::Compression::fast(),
        );
        let mut b = tar::Builder::new(gz);
        if let Some(c) = comment {
            let record = format!("comment={c}\n");
            // The record's length counts its own digits.
            let body = format!("{} {record}", record.len() + 3);
            let mut h = tar::Header::new_ustar();
            h.set_entry_type(tar::EntryType::XGlobalHeader);
            h.set_path("pax_global_header").unwrap();
            h.set_size(body.len() as u64);
            h.set_cksum();
            b.append(&h, body.as_bytes()).unwrap();
        }
        let mut h = tar::Header::new_gnu();
        h.set_path("repo-1/a.txt").unwrap();
        h.set_size(2);
        h.set_mode(0o644);
        h.set_cksum();
        b.append(&h, &b"hi"[..]).unwrap();
        b.into_inner().unwrap().finish().unwrap();
        file
    }

    #[test]
    fn an_archive_says_which_commit_it_is_of() {
        let dir = scratch("pax");
        let sha = "a96a04da020c5ca9bc881d9752d67d409436295a";
        assert_eq!(
            archive_commit(&archive_of(&dir, Some(sha))).as_deref(),
            Some(sha)
        );
        assert_eq!(archive_commit(&archive_of(&dir, None)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server of one file, whatever is asked: its address, and a place to
    /// change the file it holds.
    fn holds(file: &Path) -> (String, std::sync::Arc<std::sync::Mutex<PathBuf>>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let current = std::sync::Arc::new(std::sync::Mutex::new(file.to_path_buf()));
        let held = current.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(&stream);
                loop {
                    let mut l = String::new();
                    if reader.read_line(&mut l).unwrap_or(0) == 0 || l.trim().is_empty() {
                        break;
                    }
                }
                let bytes = std::fs::read(&*held.lock().unwrap()).unwrap();
                let mut out = &stream;
                let _ = write!(
                    out,
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    bytes.len()
                );
                let _ = out.write_all(&bytes);
            }
        });
        (url, current)
    }

    #[test]
    fn an_archive_of_another_commit_is_not_unpacked() {
        let dir = scratch("other");
        let log = dir.join("log");
        let want = "a96a04da020c5ca9bc881d9752d67d409436295a";
        let other = "b96a04da020c5ca9bc881d9752d67d409436295b";
        let wrong = dir.join("wrong.tar.gz");
        std::fs::rename(archive_of(&dir, Some(other)), &wrong).unwrap();
        let (url, current) = holds(&wrong);
        let into = dir.join("src");
        let why = archive(&url, want, "", &into, &log).unwrap_err();
        assert!(why.contains("not of") && why.contains(other), "{why}");
        assert!(!into.exists());
        // One that says nothing is no better.
        let bare = dir.join("bare.tar.gz");
        std::fs::rename(archive_of(&dir, None), &bare).unwrap();
        *current.lock().unwrap() = bare;
        let why = archive(&url, want, "", &into, &log).unwrap_err();
        assert!(why.contains("does not say"), "{why}");
        // Of the commit it names: laid out.
        let ok = dir.join("ok.tar.gz");
        std::fs::rename(archive_of(&dir, Some(want)), &ok).unwrap();
        *current.lock().unwrap() = ok;
        archive(&url, want, "", &into, &log).unwrap();
        assert_eq!(std::fs::read_to_string(into.join("a.txt")).unwrap(), "hi");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sources_are_held_to_their_digest_when_one_is_pinned() {
        let dir = scratch("tree");
        let want = "a96a04da020c5ca9bc881d9752d67d409436295a";
        let ok = dir.join("ok.tar.gz");
        std::fs::rename(archive_of(&dir, Some(want)), &ok).unwrap();
        let (url, _) = holds(&ok);
        let log = dir.join("log");
        let wrong = "0".repeat(64);
        let why = archive(&url, want, &wrong, &dir.join("one"), &log).unwrap_err();
        assert!(why.contains("not the ones the engine knows"), "{why}");
        assert!(!dir.join("one").exists());
        // The digest of what is in it, whichever way it was fetched.
        let probe = dir.join("probe");
        std::fs::create_dir_all(&probe).unwrap();
        std::fs::write(probe.join("a.txt"), "hi").unwrap();
        let digest = tree_digest(&probe).unwrap();
        archive(&url, want, &digest, &dir.join("two"), &log).unwrap();
        assert_eq!(tree_digest(&dir.join("two")).unwrap(), digest);
        // A file changed, a file added: another digest.
        std::fs::write(probe.join("b.txt"), "").unwrap();
        assert_ne!(tree_digest(&probe).unwrap(), digest);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
