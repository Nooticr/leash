//! `leash tools add`: a packaged MCP server made a set of tools of a
//! program. The package's latest version is read from its registry (npm,
//! PyPI or crates.io) and pinned; the server is started once, from the
//! program's directory, to list its tools; and the set is written at the end
//! of the program's `main.leash`, every tool named, for a person to read,
//! trim and lock.

use crate::ast::{Endpoint, File};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

/// Where a package comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Registry {
    Npm,
    Pypi,
    Crates,
}

impl Registry {
    pub fn named(s: &str) -> Option<Registry> {
        match s {
            "npm" => Some(Registry::Npm),
            "pypi" | "pip" | "uv" => Some(Registry::Pypi),
            "crates" | "cargo" | "crates.io" => Some(Registry::Crates),
            _ => None,
        }
    }
}

/// What `tools add` found and wrote.
#[derive(Debug, Clone)]
pub struct Added {
    pub set: String,
    pub version: String,
    pub command: String,
    pub args: Vec<String>,
    /// Each tool: the server's name and its description.
    pub tools: Vec<(String, String)>,
    /// The block written.
    pub block: String,
    /// What a person must do first, for a crate: install it.
    pub install: Option<String>,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("leash/", env!("CARGO_PKG_VERSION"), " (tools add)"))
        .build()
}

/// The package's latest version, as its registry says.
pub fn latest(registry: Registry, package: &str) -> Result<String, String> {
    if package.is_empty()
        || package.contains(char::is_whitespace)
        || package.contains("..")
        || package.contains(['?', '#', '\\'])
    {
        return Err(format!("`{package}` is not the name of a package"));
    }
    let url = match registry {
        Registry::Npm => format!(
            "https://registry.npmjs.org/{}/latest",
            package.replacen('/', "%2F", 1)
        ),
        Registry::Pypi => format!("https://pypi.org/pypi/{package}/json"),
        Registry::Crates => format!("https://crates.io/api/v1/crates/{package}"),
    };
    let v: Value = agent()
        .get(&url)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => format!("there is no package `{package}` there ({url})"),
            e => format!("{url}: {e}"),
        })?
        .into_json()
        .map_err(|e| format!("{url}: not JSON ({e})"))?;
    let found = match registry {
        Registry::Npm => v["version"].as_str(),
        Registry::Pypi => v["info"]["version"].as_str(),
        Registry::Crates => v["crate"]["max_stable_version"]
            .as_str()
            .or_else(|| v["crate"]["max_version"].as_str()),
    };
    found
        .map(str::to_string)
        .ok_or_else(|| format!("{url}: no version in its answer"))
}

/// How the package is started, pinned to its version.
pub fn command_of(
    registry: Registry,
    package: &str,
    version: &str,
) -> (String, Vec<String>, Option<String>) {
    match registry {
        Registry::Npm => (
            "npx".into(),
            vec!["-y".into(), format!("{package}@{version}")],
            None,
        ),
        Registry::Pypi => ("uvx".into(), vec![format!("{package}=={version}")], None),
        // A crate is a program once installed: the engine starts it by name.
        Registry::Crates => (
            package.to_string(),
            vec![],
            Some(format!("cargo install --locked {package}@{version}")),
        ),
    }
}

/// A name the program can give: letters, digits and `_`, not starting
/// with a digit.
pub fn program_name(remote: &str) -> String {
    let mut n: String = remote
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    while n.contains("__") {
        n = n.replace("__", "_");
    }
    let n = n.trim_matches('_').to_string();
    if n.is_empty() || n.starts_with(|c: char| c.is_ascii_digit()) {
        format!("t_{n}")
    } else {
        n
    }
}

/// The name of the set: the package's last part, as a name.
pub fn set_name(package: &str) -> String {
    let last = package.rsplit('/').next().unwrap_or(package);
    let short = last
        .trim_start_matches("mcp-server-")
        .trim_end_matches("-mcp-server")
        .trim_end_matches("-mcp")
        .trim_start_matches("server-");
    program_name(if short.is_empty() { last } else { short })
}

fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// The block for a set, every tool named.
pub fn block(
    set: &str,
    command: &str,
    args: &[String],
    tools: &[(String, String)],
    source: &str,
) -> String {
    let mut b = format!("\n// {source}: added by `leash tools add`. Keep the tools the program needs, then `leash tools lock`.\ntools {set} {{\n  command: {}\n", quoted(command));
    if !args.is_empty() {
        let a: Vec<String> = args.iter().map(|a| quoted(a)).collect();
        b.push_str(&format!("  args: [{}]\n", a.join(", ")));
    }
    b.push_str("  use: [\n");
    for (remote, describe) in tools {
        let name = program_name(remote);
        let short: String = describe
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(100)
            .collect();
        let entry = if &name == remote {
            name
        } else {
            format!("{} as {name}", quoted(remote))
        };
        b.push_str(&format!(
            "    {entry},{}\n",
            if short.is_empty() {
                String::new()
            } else {
                format!("  // {short}")
            }
        ));
    }
    b.push_str("  ]\n  timeout: 60s\n}\n");
    b
}

/// The tools a server started this way lists.
pub fn listing(
    dir: &Path,
    set: &str,
    command: &str,
    args: &[String],
) -> Result<Vec<(String, String)>, String> {
    let file = File {
        root: Some(dir.to_path_buf()),
        tools: vec![Endpoint {
            name: set.to_string(),
            command: Some(command.to_string()),
            args: args.to_vec(),
            timeout: Some("120s".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut host = crate::live::LiveHost::new(&std::sync::Arc::new(file));
    let listed = host.listed(set)?;
    Ok(listed
        .iter()
        .filter_map(|t| {
            Some((
                t["name"].as_str()?.to_string(),
                t["description"].as_str().unwrap_or("").to_string(),
            ))
        })
        .collect())
}

/// Adds the package to the program in `dir`.
pub fn add(
    dir: &Path,
    registry: Registry,
    package: &str,
    set: Option<&str>,
    version: Option<&str>,
) -> Result<Added, String> {
    let main = dir.join("main.leash");
    if !main.is_file() {
        return Err(format!("{}: no main.leash here", dir.display()));
    }
    let version = match version {
        Some(v) => v.to_string(),
        None => latest(registry, package)?,
    };
    let set = set.map(str::to_string).unwrap_or_else(|| set_name(package));
    if set.is_empty() || !set.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("`{set}` is not a name a set can have"));
    }
    let text = std::fs::read_to_string(&main).map_err(|e| format!("{}: {e}", main.display()))?;
    if text.lines().any(|l| {
        l.trim_start().starts_with(&format!("tools {set} "))
            || l.trim() == format!("tools {set} {{")
    }) {
        return Err(format!(
            "main.leash has a set `{set}` already: give another name with --as"
        ));
    }
    let (command, args, install) = command_of(registry, package, &version);
    if !crate::machine::found(&command) {
        return Err(match &install {
            Some(i) => {
                format!("`{command}` is not on this machine's PATH: install it first (`{i}`)")
            }
            None => format!("`{command}` is not on this machine's PATH: it starts the package"),
        });
    }
    let tools = listing(dir, &set, &command, &args)?;
    if tools.is_empty() {
        return Err(format!("{package} {version} lists no tool"));
    }
    let source = match registry {
        Registry::Npm => format!("npm {package} {version}"),
        Registry::Pypi => format!("PyPI {package} {version}"),
        Registry::Crates => format!("crates.io {package} {version}"),
    };
    let block = block(&set, &command, &args, &tools, &source);
    let mut out = text;
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&block);
    std::fs::write(&main, out).map_err(|e| format!("{}: {e}", main.display()))?;
    Ok(Added {
        set,
        version,
        command,
        args,
        tools,
        block,
        install,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_commands() {
        assert_eq!(
            set_name("@modelcontextprotocol/server-filesystem"),
            "filesystem"
        );
        assert_eq!(set_name("mcp-server-git"), "git");
        assert_eq!(set_name("notion-mcp"), "notion");
        assert_eq!(program_name("notion-fetch"), "notion_fetch");
        assert_eq!(program_name("2fa"), "t_2fa");
        assert_eq!(
            command_of(Registry::Pypi, "mcp-server-git", "2025.9.25"),
            ("uvx".into(), vec!["mcp-server-git==2025.9.25".into()], None)
        );
        assert_eq!(
            command_of(Registry::Npm, "@scope/x", "1.2.0").1,
            vec!["-y".to_string(), "@scope/x@1.2.0".into()]
        );
    }

    #[test]
    fn a_block_renames_what_the_program_cannot_say() {
        let b = block(
            "notion",
            "npx",
            &["-y".into(), "notion@1".into()],
            &[
                ("notion-fetch".into(), "Fetch a page.".into()),
                ("search".into(), String::new()),
            ],
            "npm notion 1",
        );
        assert!(
            b.contains("\"notion-fetch\" as notion_fetch,  // Fetch a page."),
            "{b}"
        );
        assert!(b.contains("    search,\n"), "{b}");
        assert!(b.contains("args: [\"-y\", \"notion@1\"]"), "{b}");
    }
}
