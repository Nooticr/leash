// Bakes the commit and the date into `leash --version`.
//
// The release workflow sets LEASH_GIT_COMMIT and LEASH_BUILD_DATE. Without
// them (a plain `cargo build`) the commit is asked of git if there is one,
// and the date is left out; with neither, the version stands alone.
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=LEASH_GIT_COMMIT");
    println!("cargo:rerun-if-env-changed=LEASH_BUILD_DATE");
    println!("cargo:rerun-if-changed=.git/HEAD");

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
