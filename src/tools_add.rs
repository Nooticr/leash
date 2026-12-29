//! `leash tools add`: a packaged MCP server made a set of tools of a
//! program. The package's latest version is read from its registry (npm,
//! PyPI or crates.io) and pinned; the server is started once, from the
//! program's directory, to list its tools; and the set is written at the end
//! of the program's `main.leash`, every tool named, for a person to read,
//! trim and lock.

use crate::ast::{ApiTool, Endpoint, File};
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

fn agent(url: &str) -> ureq::Agent {
    crate::net::on_its_way(ureq::AgentBuilder::new(), url)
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
    let v: Value = agent(&url)
        .get(&url)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => format!("there is no package `{package}` there ({url})"),
            e => format!("{e}{}", crate::net::way(&url)),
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

/// How many addresses are written out: a server may list every file it has.
const MOST_READ: usize = 20;

/// The block for a set, every tool named.
pub fn block(
    set: &str,
    command: &str,
    args: &[String],
    tools: &[(String, String)],
    reads: &[String],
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
    b.push_str("  ]\n");
    // Read when the program says so, in its own words: written as comments.
    if !reads.is_empty() {
        b.push_str("  // It gives these beside its tools. To read one, uncomment its line and say what it is for:\n");
        for r in reads.iter().take(MOST_READ) {
            b.push_str(&format!("  // {r}\n"));
        }
        if reads.len() > MOST_READ {
            b.push_str(&format!("  // and {} more\n", reads.len() - MOST_READ));
        }
    }
    b.push_str("  timeout: 60s\n}\n");
    b
}

/// A tool the program can write for what a server gives by its address: a
/// line of it, or none when the address takes something no input can be.
fn reader(given: &Value) -> Option<String> {
    let uri = given["uri"].as_str().or(given["uriTemplate"].as_str())?;
    let words = |k: &str| {
        // What describes a tool is plain text: no `{...}` in it.
        let said = given[k].as_str().unwrap_or("").replace(['{', '}'], "");
        let said: Vec<&str> = said.split_whitespace().collect();
        said.join(" ").chars().take(100).collect::<String>()
    };
    let tool = ApiTool {
        method: "resource".into(),
        path: uri.to_string(),
        ..Default::default()
    };
    let mut takes = vec![];
    if given["uri"].is_null() {
        let mut seen = vec![];
        for h in tool.holes()? {
            if h.name.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            if seen.contains(&h.name) {
                continue;
            }
            seen.push(h.name);
            let ty = if h.each { "List<Text>" } else { "Text" };
            takes.push(match h.op.leaves_out() {
                true => format!("{}: {ty}? = none", h.name),
                false => format!("{}: {ty}", h.name),
            });
        }
    } else if uri.contains('{') {
        return None;
    }
    let name = match words("name") {
        n if n.is_empty() => uri.to_string(),
        n => n,
    };
    let does = match words("description") {
        d if d.is_empty() => format!("Read {name}"),
        d => d,
    };
    Some(format!(
        "tool {}({}) -> Text resource {} {}",
        program_name(&format!("read {name}")),
        takes.join(", "),
        quoted(uri),
        quoted(&does)
    ))
}

/// The same for a prompt of the server: what it takes, by the names it has.
fn asker(given: &Value) -> Option<String> {
    let name = given["name"].as_str().filter(|n| !n.is_empty())?;
    let mut takes = vec![];
    for a in given["arguments"].as_array().into_iter().flatten() {
        let its = a["name"].as_str()?;
        let plain = its.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && its.starts_with(|c: char| c.is_ascii_lowercase());
        let own = match plain {
            true => its.to_string(),
            false => program_name(its),
        };
        let called = match own == its {
            true => String::new(),
            false => format!(" as {}", quoted(its)),
        };
        takes.push(match a["required"] == true {
            true => format!("{own}: Text{called}"),
            false => format!("{own}: Text?{called} = none"),
        });
    }
    let said = given["description"].as_str().unwrap_or("");
    let said = said.replace(['{', '}'], "");
    let said: Vec<&str> = said.split_whitespace().collect();
    let said: String = said.join(" ").chars().take(100).collect();
    Some(format!(
        "tool {}({}) -> Text prompt {} {}",
        program_name(&format!("ask {name}")),
        takes.join(", "),
        quoted(name),
        quoted(&match said.is_empty() {
            true => format!("The words of the prompt {name}"),
            false => said,
        })
    ))
}

/// What a server started this way lists: its tools, each with what it says
/// of it, and the tools a program can write to read what it gives by its
/// address.
type Listing = (Vec<(String, String)>, Vec<String>);

pub fn listing(dir: &Path, set: &str, command: &str, args: &[String]) -> Result<Listing, String> {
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
    let given = host.given(set);
    // One that only gives what it holds may not know what a tool is.
    let listed = match host.listed(set) {
        Err(_) if !given.is_empty() => vec![],
        listed => listed?,
    };
    let tools = listed
        .iter()
        .filter_map(|t| {
            Some((
                t["name"].as_str()?.to_string(),
                t["description"].as_str().unwrap_or("").to_string(),
            ))
        })
        .collect();
    let mut reads: Vec<String> = given.iter().filter_map(reader).collect();
    reads.extend(host.prompts(set).iter().filter_map(asker));
    Ok((tools, reads))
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
    let (tools, reads) = listing(dir, &set, &command, &args)?;
    if tools.is_empty() && reads.is_empty() {
        return Err(format!(
            "{package} {version} lists no tool, and nothing to read"
        ));
    }
    let source = match registry {
        Registry::Npm => format!("npm {package} {version}"),
        Registry::Pypi => format!("PyPI {package} {version}"),
        Registry::Crates => format!("crates.io {package} {version}"),
    };
    let block = block(&set, &command, &args, &tools, &reads, &source);
    let mut out = text;
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&block);
    crate::durable::rewrite(&main, out.as_bytes())
        .map_err(|e| format!("{}: {e}", main.display()))?;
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
    use serde_json::json;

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
            &["tool read_a() -> Text resource \"n://a\" \"Read a\"".into()],
            "npm notion 1",
        );
        assert!(
            b.contains("\"notion-fetch\" as notion_fetch,  // Fetch a page."),
            "{b}"
        );
        assert!(b.contains("    search,\n"), "{b}");
        assert!(b.contains("args: [\"-y\", \"notion@1\"]"), "{b}");
        assert!(b.contains("  // tool read_a() -> Text resource"), "{b}");
    }

    #[test]
    fn what_a_server_gives_is_written_as_a_tool_that_reads_it() {
        let line = |v: Value| reader(&v);
        assert_eq!(
            line(
                json!({"uri": "docs://guide.md", "name": "guide.md", "description": "The\n guide"})
            )
            .as_deref(),
            Some(r#"tool read_guide_md() -> Text resource "docs://guide.md" "The guide""#)
        );
        assert_eq!(
            line(json!({"uriTemplate": "docs://{lang}/{+path}", "name": "Page", "description": "The page {path}"})).as_deref(),
            Some(
                r#"tool read_page(lang: Text, path: Text) -> Text resource "docs://{lang}/{+path}" "The page path""#
            )
        );
        // A part that may be left out is an input that may be none.
        assert_eq!(
            line(json!({"uriTemplate": "docs://x{?q,lang}", "name": "x"})).as_deref(),
            Some(
                r#"tool read_x(q: Text? = none, lang: Text? = none) -> Text resource "docs://x{?q,lang}" "Read x""#
            )
        );
        // An address no input of a tool can fill.
        assert_eq!(line(json!({"uri": "docs://{odd}", "name": "x"})), None);
    }
}
