// Bakes the commit and the date into `leash --version`.
//
// The release workflow sets LEASH_GIT_COMMIT and LEASH_BUILD_DATE. Without
// them (a plain `cargo build`) the commit is asked of git if there is one,
// and the date is left out; with neither, the version stands alone.
use std::process::Command;

fn main() {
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
