//! Models fetched from the Hugging Face hub, once, into a cache on this
//! machine: `huggingface::download("Qwen/Qwen2.5-0.5B-Instruct-GGUF",
//! "q4_k_m")`, or an agent whose model is `huggingface(...)`.

use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

/// Where models are kept: `SPINA_MODELS`, or `~/.cache/spina/models`.
pub fn cache() -> PathBuf {
    if let Some(d) = std::env::var_os("SPINA_MODELS") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".cache").join("spina").join("models")
}

/// The hub's address: `SPINA_HUB_URL`, for a mirror, or the hub itself.
fn base() -> String {
    std::env::var("SPINA_HUB_URL")
        .unwrap_or_else(|_| "https://huggingface.co".into())
        .trim_end_matches('/')
        .to_string()
}

/// `*` for any run of characters; without one, the pattern is a part of
/// the name. Capitals do not count.
pub fn matches(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_lowercase(), name.to_lowercase());
    if !p.contains('*') {
        return n.contains(&p);
    }
    let parts: Vec<&str> = p.split('*').collect();
    let mut rest = n.as_str();
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return part.is_empty() || rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    rest.is_empty()
}

fn agent(url: &str) -> ureq::Agent {
    // A mirror on this machine is reached directly, not through a proxy.
    let local = url.contains("://127.0.0.1") || url.contains("://localhost");
    ureq::AgentBuilder::new()
        .try_proxy_from_env(!local)
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(120))
        .build()
}

fn get(url: &str) -> Result<ureq::Response, String> {
    let mut req = agent(url).get(url);
    if let Ok(token) = std::env::var("HF_TOKEN") {
        if !token.is_empty() {
            req = req.set("authorization", &format!("Bearer {token}"));
        }
    }
    req.call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("the hub answered {code} for {url}"),
        other => format!("the hub could not be reached: {other}"),
    })
}

/// The file of a repository that a pattern names: one, or a refusal that
/// lists what there is.
pub fn pick(repo: &str, pattern: &str) -> Result<String, String> {
    let ok = |s: &str, extra: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c) || extra.contains(c))
    };
    if !ok(repo, "/") || repo.matches('/').count() != 1 || repo.contains("..") {
        return Err(format!(
            "`{repo}` is not a repository of the hub: write `owner/name`"
        ));
    }
    if !ok(pattern, "*") {
        return Err(format!("`{pattern}` is not a file name or a part of one"));
    }
    let r = get(&format!("{}/api/models/{repo}", base()))?;
    let v: Value = r
        .into_json()
        .map_err(|e| format!("the hub's answer: {e}"))?;
    let all: Vec<String> = v["siblings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["rfilename"].as_str().map(String::from))
        .collect();
    let mut found: Vec<&String> = all.iter().filter(|f| matches(pattern, f)).collect();
    // A model file, where the pattern names several things.
    if found.len() > 1 {
        let models: Vec<&String> = found
            .iter()
            .copied()
            .filter(|f| f.ends_with(".gguf"))
            .collect();
        if !models.is_empty() {
            found = models;
        }
    }
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!(
            "no file of `{repo}` matches `{pattern}`. It has: {}",
            all.iter().take(30).cloned().collect::<Vec<_>>().join(", ")
        )),
        many => Err(format!(
            "`{pattern}` matches {} files of `{repo}`: {}. Name one",
            many.len(),
            many.iter()
                .take(12)
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The model on this machine, downloaded the first time it is asked for.
/// Answers its path.
pub fn download(repo: &str, pattern: &str) -> Result<String, String> {
    let file = pick(repo, pattern)?;
    if file.split('/').any(|p| p == ".." || p.is_empty()) {
        return Err(format!("`{file}` is not a file name"));
    }
    let path = cache().join(repo).join(&file);
    if path.metadata().is_ok_and(|m| m.len() > 0) {
        return Ok(path.to_string_lossy().to_string());
    }
    std::fs::create_dir_all(path.parent().unwrap())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let part = path.with_extension("part");
    let r = get(&format!("{}/{repo}/resolve/main/{file}", base()))?;
    let mut reader = r.into_reader();
    let mut out = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    std::io::copy(&mut reader, &mut out).map_err(|e| format!("downloading `{file}`: {e}"))?;
    out.flush().map_err(|e| e.to_string())?;
    // Only a whole file takes the name: a download cut halfway is fetched
    // again, not mistaken for the model.
    std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_string_lossy().to_string())
}
