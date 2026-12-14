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
    // Without a home, the system's temporary folder: never a folder named
    // after wherever the program happens to be started.
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .unwrap_or_else(|| std::env::temp_dir().join("spina"));
    home.join(".cache").join("spina").join("models")
}

/// The hub's address: `SPINA_HUB_URL`, for a mirror, or the hub itself.
pub fn base() -> String {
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
    // The token goes to the hub over https only, never to a plain address.
    if let Ok(token) = std::env::var("HF_TOKEN") {
        if !token.is_empty() && url.starts_with("https://") {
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
    let found = narrow(
        pattern,
        all.iter().filter(|f| matches(pattern, f)).collect(),
    );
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
/// A file already in the cache that the pattern names, without asking the
/// hub: a model fetched once is used offline after that.
/// Of the files a pattern matches, the one it means, where it matches
/// several: a model file (`.gguf`) before any other; then, unless the
/// pattern asks for one, not a vision projector (`mmproj-…`, fetched apart
/// beside the model it serves) nor a draft model (`mtp-…`); then the file the pattern names exactly,
/// `.gguf` written or not. `Q8_0` in a repository that holds
/// `Qwen3.5-0.8B-Q8_0.gguf` and `mmproj-Qwen3.5-0.8B-Q8_0.gguf` is the first.
fn narrow<'a>(pattern: &str, mut found: Vec<&'a String>) -> Vec<&'a String> {
    let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_lowercase();
    let keep = |found: &mut Vec<&'a String>, f: &dyn Fn(&str) -> bool| {
        if found.len() > 1 {
            let kept: Vec<&'a String> = found.iter().copied().filter(|n| f(n)).collect();
            if !kept.is_empty() {
                *found = kept;
            }
        }
    };
    let p = pattern.to_lowercase();
    keep(&mut found, &|n| n.ends_with(".gguf"));
    if !p.contains("mmproj") {
        keep(&mut found, &|n| !base(n).starts_with("mmproj"));
    }
    // Nor the small draft model some repositories keep beside the model
    // for speculative decoding (`mtp-…`, Gemma 4's), unless asked for.
    if !p.contains("mtp") {
        keep(&mut found, &|n| !base(n).starts_with("mtp-"));
    }
    keep(&mut found, &|n| {
        let b = base(n);
        b == p || b.strip_suffix(".gguf") == Some(p.as_str())
    });
    found
}

fn cached(repo: &str, pattern: &str) -> Option<String> {
    let dir = cache().join(repo);
    let mut found: Vec<PathBuf> = Vec::new();
    let mut stack = vec![dir.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let p = e.path();
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(p);
            } else if t.is_file() && !p.to_string_lossy().contains(".part") {
                let rel = p.strip_prefix(&dir).ok()?.to_string_lossy().to_string();
                if matches(pattern, &rel) && e.metadata().is_ok_and(|m| m.len() > 0) {
                    found.push(p);
                }
            }
        }
    }
    let names: Vec<String> = found
        .iter()
        .map(|p| {
            p.strip_prefix(&dir)
                .unwrap_or(p)
                .to_string_lossy()
                .to_string()
        })
        .collect();
    match narrow(pattern, names.iter().collect()).as_slice() {
        [one] => Some(dir.join(one).to_string_lossy().to_string()),
        _ => None,
    }
}

pub fn download(repo: &str, pattern: &str) -> Result<String, String> {
    if repo.split('/').any(|p| p == ".." || p.is_empty()) || repo.starts_with('/') {
        return Err(format!("`{repo}` is not a repository's name"));
    }
    if let Some(path) = cached(repo, pattern) {
        return Ok(path);
    }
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
    // A name of this download's own: two runs fetching the same model at
    // once each write their own copy, and the second rename is harmless.
    let mut part = path.clone().into_os_string();
    part.push(format!(
        ".part-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let part = PathBuf::from(part);
    let r = get(&format!("{}/{repo}/resolve/main/{file}", base()))?;
    let expected: Option<u64> = r.header("content-length").and_then(|v| v.parse().ok());
    let mut reader = r.into_reader();
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .map_err(|e| format!("{}: {e}", part.display()))?;
    // A model is hundreds of megabytes: said when it begins, and now and
    // then how far it is, so that nobody wonders what is going on.
    let size = match expected {
        Some(n) => format!(" ({} MB)", n / 1_000_000),
        None => String::new(),
    };
    eprintln!("spina: fetching the model {repo}/{file}{size}, once");
    let began = std::time::Instant::now();
    let copied = (|| -> std::io::Result<u64> {
        use std::io::Read;
        let mut buf = vec![0u8; 1 << 16];
        let (mut got, mut told) = (0u64, std::time::Instant::now());
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                return Ok(got);
            }
            out.write_all(&buf[..n])?;
            got += n as u64;
            if told.elapsed() >= Duration::from_secs(15) {
                told = std::time::Instant::now();
                match expected {
                    Some(all) if all > 0 => eprintln!(
                        "spina: fetching the model: {} of {} MB",
                        got / 1_000_000,
                        all / 1_000_000
                    ),
                    _ => eprintln!("spina: fetching the model: {} MB", got / 1_000_000),
                }
            }
        }
    })();
    let got = copied.map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("downloading `{file}`: {e}")
    })?;
    if began.elapsed() >= Duration::from_secs(15) {
        eprintln!("spina: the model is fetched");
    }
    out.flush().map_err(|e| e.to_string())?;
    // Without a size announced, a download cut short could not be told
    // from a whole one: it is not kept.
    if expected != Some(got) || got == 0 {
        let _ = std::fs::remove_file(&part);
        return Err(format!(
            "downloading `{file}`: {got} bytes came, {} were announced",
            expected.map(|n| n.to_string()).unwrap_or("more".into())
        ));
    }
    // Only a whole file takes the name: a download cut halfway is fetched
    // again, not mistaken for the model.
    std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::{matches, narrow};

    fn pick<'a>(pattern: &str, files: &'a [String]) -> Vec<&'a str> {
        narrow(
            pattern,
            files.iter().filter(|f| matches(pattern, f)).collect(),
        )
        .into_iter()
        .map(|s| s.as_str())
        .collect()
    }

    #[test]
    fn a_pattern_that_matches_a_model_and_its_projector_means_the_model() {
        let files: Vec<String> = [
            "Qwen3.5-0.8B-Q8_0.gguf",
            "mmproj-Qwen3.5-0.8B-Q8_0.gguf",
            "README.md",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(pick("Q8_0", &files[..2]), ["Qwen3.5-0.8B-Q8_0.gguf"]);
        assert_eq!(
            pick("Qwen3.5-0.8B-Q8_0.gguf", &files[..2]),
            ["Qwen3.5-0.8B-Q8_0.gguf"]
        );
        // Asked for, the projector is the one.
        assert_eq!(
            pick("mmproj-*", &files[1..2]),
            ["mmproj-Qwen3.5-0.8B-Q8_0.gguf"]
        );
        // Two models still need a choice: none is guessed.
        let two: Vec<String> = ["m-Q4_K_M.gguf", "m-Q4_K_S.gguf"]
            .map(String::from)
            .to_vec();
        assert_eq!(pick("Q4_K", &two).len(), 2);
        // Named exactly, one of them is.
        assert_eq!(pick("m-Q4_K_M", &two), ["m-Q4_K_M.gguf"]);
    }

    /// ggml-org's Gemma 4 repositories hold, for each quantization, the
    /// model, its projector and a draft model for speculative decoding.
    #[test]
    fn a_pattern_that_matches_a_model_and_its_draft_means_the_model() {
        let files: Vec<String> = [
            "gemma-4-E2B-it-Q8_0.gguf",
            "mmproj-gemma-4-E2B-it-Q8_0.gguf",
            "mtp-gemma-4-E2B-it-Q8_0.gguf",
            "gemma-4-E2B-it-Q4_0.gguf",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(pick("Q8_0", &files), ["gemma-4-E2B-it-Q8_0.gguf"]);
        assert_eq!(
            pick("gemma-4-E2B-it-Q8_0", &files),
            ["gemma-4-E2B-it-Q8_0.gguf"]
        );
        // Asked for, the draft is the one.
        assert_eq!(pick("mtp-*Q8_0*", &files), ["mtp-gemma-4-E2B-it-Q8_0.gguf"]);
    }
}
