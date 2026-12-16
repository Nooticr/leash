// Bakes the commit and the date into `leash --version`.
//
// The release workflow sets LEASH_GIT_COMMIT and LEASH_BUILD_DATE. Without
// them (a plain `cargo build`) the commit is asked of git if there is one,
// and the date is left out; with neither, the version stands alone.
use std::process::Command;

fn main() {
    embed_examples();
    println!("cargo:rerun-if-env-changed=LEASH_GIT_COMMIT");
    println!("cargo:rerun-if-env-changed=LEASH_BUILD_DATE");
    // The files that say which commit this is, wherever git keeps them: in a
    // worktree `.git` is a file, and naming a path that does not exist would
    // run this script (and link again) on every build.
    println!("cargo:rerun-if-changed=build.rs");
    let git_path = |p: &str| -> Option<String> {
        let out = Command::new("git")
            .args(["rev-parse", "--git-path", p])
            .output()
            .ok()?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && std::path::Path::new(&path).exists()).then_some(path)
    };
    if let Some(head) = git_path("HEAD") {
        println!("cargo:rerun-if-changed={head}");
        let branch = std::fs::read_to_string(&head).unwrap_or_default();
        if let Some(r) = branch.trim().strip_prefix("ref: ") {
            match git_path(r) {
                Some(file) => println!("cargo:rerun-if-changed={file}"),
                None => {
                    if let Some(packed) = git_path("packed-refs") {
                        println!("cargo:rerun-if-changed={packed}");
                    }
                }
            }
        }
    }

    let commit = std::env::var("LEASH_GIT_COMMIT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let out = Command::new("git")
                .args(["rev-parse", "--short=9", "HEAD"])
                .output()
                .ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
                .filter(|s| !s.is_empty())
        });
    let date = std::env::var("LEASH_BUILD_DATE")
        .ok()
        .filter(|s| !s.trim().is_empty());

    let mut parts = vec![];
    if let Some(c) = commit {
        parts.push(c.trim().chars().take(9).collect::<String>());
    }
    if let Some(d) = date {
        parts.push(d.trim().to_string());
    }
    let detail = if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join(" "))
    };
    println!(
        "cargo:rustc-env=LEASH_VERSION_LINE=leash {}{}",
        std::env::var("CARGO_PKG_VERSION").unwrap_or_default(),
        detail
    );
}

/// The examples, inside the binary: `leash new <dir> --from <example>` has
/// no checkout to read them from. A table of (example, path inside it, bytes)
/// is written to OUT_DIR and included by src/templates.rs.
fn embed_examples() {
    use std::fmt::Write as _;
    use std::path::Path;

    // One watch on the folder: cargo looks at the files under it by their
    // modification times, which is a walk of a few hundred small files.
    println!("cargo:rerun-if-changed=examples");

    const MAX_BYTES: u64 = 1 << 20;
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()))
        .join("examples");
    let out = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("templates.rs");

    // Every file under `dir`, as a path relative to it. Dot-directories
    // (`.leash/`, a run's keeping), `runs/`, `.env` and journals are what a
    // program makes or keeps secret: none of them is part of an example.
    fn walk(dir: &Path, rel: &str, files: &mut Vec<String>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = read.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(kind) = e.file_type() else { continue };
            let here = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_dir() {
                if name.starts_with('.') || name == "runs" {
                    continue;
                }
                walk(&e.path(), &here, files);
            } else if kind.is_file() {
                if name == ".env" || name.ends_with(".jsonl") {
                    continue;
                }
                if e.metadata().map(|m| m.len() > MAX_BYTES).unwrap_or(true) {
                    continue;
                }
                files.push(here);
            }
        }
    }

    let mut src = String::from("pub static EXAMPLE_FILES: &[(&str, &str, &[u8])] = &[\n");
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .map(|r| r.filter_map(Result::ok).collect())
        .unwrap_or_default();
    dirs.sort_by_key(|e| e.file_name());
    for d in dirs {
        let name = d.file_name().to_string_lossy().to_string();
        if !d.file_type().map(|t| t.is_dir()).unwrap_or(false) || name.starts_with('.') {
            continue;
        }
        let mut files = vec![];
        walk(&d.path(), "", &mut files);
        for f in files {
            let abs = d.path().join(&f);
            let _ = writeln!(
                src,
                "    ({name:?}, {f:?}, include_bytes!({:?})),",
                abs.to_string_lossy()
            );
        }
    }
    src.push_str("];\n");
    // Not rewritten when it is the same: the compiler has nothing to redo.
    if std::fs::read_to_string(&out)
        .map(|old| old != src)
        .unwrap_or(true)
    {
        std::fs::write(&out, src).expect("write templates.rs");
    }
}
