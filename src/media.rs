//! Models that hear, speak and draw: `does: speech_to_text`,
//! `text_to_speech`, `text_to_image`, or a model of the catalogue under one
//! of those (`hub::speech_to_text::whisper_tiny`).
//!
//! Each is asked one thing a task, over the address OpenAI gave its kind,
//! which the servers of open models answer too: `/audio/transcriptions`
//! takes a recording and answers what it says, `/audio/speech` takes a text
//! and answers a recording, `/images/generations` takes a text and answers
//! a picture. A recording or a picture is a file: the engine writes it
//! under `out/` beside the program (or `LEASH_OUT`), looks at its first
//! bytes to see that it is what it should be, and hands in its path.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// How a recording's file may end.
pub const AUDIO: [&str; 11] = [
    "wav", "mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "webm", "mp4", "mpga",
];
/// How a picture's file may end.
pub const IMAGE: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];

/// Whether a text is the path of a file of one of these endings: one line,
/// a name, a dot, the ending.
pub fn named_as(path: &str, endings: &[&str]) -> bool {
    if path.trim() != path || path.chars().any(|c| c.is_control()) {
        return false;
    }
    match path.rsplit_once('.') {
        Some((stem, end)) => {
            !stem.is_empty()
                && !stem.ends_with(['/', '\\'])
                && endings.contains(&end.to_ascii_lowercase().as_str())
        }
        None => false,
    }
}

/// What a file is, by its first bytes: how its name ends, and whether it
/// is a recording (or else a picture).
pub fn sniff(bytes: &[u8]) -> Option<(&'static str, bool)> {
    let at = |from: usize, what: &[u8]| bytes.get(from..from + what.len()) == Some(what);
    Some(match () {
        _ if at(0, b"RIFF") && at(8, b"WAVE") => ("wav", true),
        _ if at(0, b"RIFF") && at(8, b"WEBP") => ("webp", false),
        _ if at(0, b"ID3") => ("mp3", true),
        _ if at(0, b"OggS") => ("ogg", true),
        _ if at(0, b"fLaC") => ("flac", true),
        _ if at(0, b"\x89PNG\r\n\x1a\n") => ("png", false),
        _ if at(0, b"\xff\xd8\xff") => ("jpg", false),
        _ if at(0, b"GIF8") => ("gif", false),
        _ if at(0, b"BM") => ("bmp", false),
        // An MP3 with no tag begins on a frame: eleven set bits.
        _ if bytes.len() > 2 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0 => ("mp3", true),
        _ => return None,
    })
}

/// Bytes written as base64, as a server writes a picture into JSON.
pub fn decode64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u8);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return Err("not base64".into()),
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// Where what a task makes is written, without its ending: a folder for
/// the run under `LEASH_OUT` or `out/` beside the program, and a name
/// that is the task's and the attempt's. The same when a process that died
/// plays the attempt again: the file is written over, not twice.
pub fn place(root: Option<&Path>, key: &str, task: &str) -> Result<PathBuf, String> {
    let safe = |s: &str| -> String {
        let s: String = s
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        s.trim_matches('-').to_string()
    };
    let (run, rest) = key.split_once(':').unwrap_or(("run", key));
    let base = match std::env::var_os("LEASH_OUT").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => root.unwrap_or(Path::new(".")).join("out"),
    };
    let dir = base.join(match safe(run).as_str() {
        "" => "run".to_string(),
        run => run.to_string(),
    });
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Written out in full: a path that means the same wherever the engine
    // is started from next.
    let dir = dir.canonicalize().unwrap_or(dir);
    Ok(dir.join(format!("{}-{}", safe(task), safe(rest))))
}

/// The recording a task that hears is given: the one of its `reads:`. A
/// path is read from where the engine was started, or from the program's
/// own folder.
pub fn recording(reads: &[String], inputs: &Value, root: Option<&Path>) -> Result<PathBuf, String> {
    let said: Vec<(&String, &str)> = reads
        .iter()
        .filter_map(|n| inputs.get(n).and_then(Value::as_str).map(|v| (n, v)))
        .filter(|(_, v)| named_as(v, &AUDIO))
        .collect();
    let (name, path) = match said.as_slice() {
        [one] => *one,
        [] => {
            return Err(
                "it writes down what a recording says, and its task gives it none: `reads: [recording]`, where `recording` is an `Audio`".into(),
            )
        }
        many => {
            return Err(format!(
                "it writes down what one recording says, and its task gives it {}: {}",
                many.len(),
                many.iter()
                    .map(|(n, _)| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
    };
    let given = Path::new(path);
    let found = if given.is_file() {
        Some(given.to_path_buf())
    } else {
        root.map(|r| r.join(given)).filter(|p| p.is_file())
    };
    found.ok_or_else(|| format!("`{name}` is {path}, and there is no such file"))
}

/// The request with its key, if it has one, and what the agent's `headers`
/// say beside.
fn keyed(req: ureq::Request, headers: &[(&str, String)]) -> ureq::Request {
    headers.iter().fold(req, |r, (k, v)| r.set(k, v))
}

/// A request sent, and asked again a few times of a server that is busy or
/// still reading its model.
fn sent(
    url: &str,
    send: impl Fn() -> Result<ureq::Response, Box<ureq::Error>>,
) -> Result<ureq::Response, String> {
    let mut tries = 0u64;
    loop {
        tries += 1;
        let (code, r) = match send().map_err(|e| *e) {
            Ok(r) => return crate::net::redirected(url, &r).map_or(Ok(r), Err),
            Err(ureq::Error::Status(code, r)) => (code, r),
            Err(e) => {
                return Err(crate::redact::text(&format!(
                    "{}: {e}",
                    crate::net::hide(url)
                )))
            }
        };
        if matches!(code, 429 | 500 | 502 | 503 | 529) && tries < 4 {
            let wait = r.header("retry-after").and_then(|v| v.parse::<u64>().ok());
            std::thread::sleep(std::time::Duration::from_secs(
                wait.unwrap_or(tries * 2).min(20),
            ));
            continue;
        }
        let text = r.into_string().unwrap_or_default();
        let short: String = text.chars().take(300).collect();
        return Err(crate::redact::text(&format!(
            "HTTP {code} from {}: {short}",
            crate::net::hide(url)
        )));
    }
}

/// The whole of an answer that is a file, up to a size no recording or
/// picture of one task reaches.
pub fn bytes_of(url: &str, r: ureq::Response) -> Result<Vec<u8>, String> {
    use std::io::Read;
    const MOST: u64 = 512 * 1024 * 1024;
    let mut out = vec![];
    r.into_reader()
        .take(MOST + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("{url}: {e}"))?;
    if out.len() as u64 > MOST {
        return Err(format!("{url}: more than 512 MB came back"));
    }
    Ok(out)
}

/// The file written, named by what its first bytes say it is.
fn kept(bytes: &[u8], to: &Path, audio: bool, from: &str) -> Result<String, String> {
    let what = if audio { "a recording" } else { "a picture" };
    let ending = match sniff(bytes) {
        Some((ending, is_audio)) if is_audio == audio => ending,
        Some((ending, _)) => {
            return Err(format!(
                "{from} answered a .{ending} file, where {what} was asked for"
            ))
        }
        None => {
            let seen: String = String::from_utf8_lossy(&bytes[..bytes.len().min(120)])
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            return Err(format!(
                "{from} answered {} bytes that are not {what}: {seen}",
                bytes.len()
            ));
        }
    };
    let path = to.with_file_name(format!(
        "{}.{ending}",
        to.file_name().unwrap_or_default().to_string_lossy()
    ));
    std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_string_lossy().to_string())
}

/// What a recording says, as the model hears it. `hint` is the task's own
/// words, if it has any: names and terms the recording is likely to hold.
pub fn hear(
    http: &ureq::Agent,
    base: &str,
    headers: &[(&str, String)],
    model: &str,
    file: &Path,
    language: Option<&str>,
    hint: &str,
) -> Result<String, String> {
    let url = format!("{base}/audio/transcriptions");
    crate::net::guard(&url, crate::net::carries_a_key(headers))?;
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if bytes.is_empty() {
        return Err(format!("{} is empty", file.display()));
    }
    let name: String = file
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut fields = vec![("model", model), ("response_format", "json")];
    if let Some(l) = language {
        fields.push(("language", l));
    }
    if !hint.is_empty() {
        fields.push(("prompt", hint));
    }
    // A boundary no part can hold: the parts are a few words and a file
    // whose bytes are looked through for it.
    let mut boundary = format!("leash-{:016x}", bytes.len() as u64 ^ 0x9e37_79b9_7f4a_7c15);
    while bytes
        .windows(boundary.len())
        .any(|w| w == boundary.as_bytes())
    {
        boundary.push('x');
    }
    let mut body = vec![];
    for (k, v) in &fields {
        body.extend_from_slice(
            format!("--{boundary}\r\ncontent-disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!("--{boundary}\r\ncontent-disposition: form-data; name=\"file\"; filename=\"{name}\"\r\ncontent-type: application/octet-stream\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let ctype = format!("multipart/form-data; boundary={boundary}");
    let r = sent(&url, || {
        keyed(http.post(&url), headers)
            .set("content-type", &ctype)
            .send_bytes(&body)
            .map_err(Box::new)
    })?;
    let text = r.into_string().map_err(|e| format!("{url}: {e}"))?;
    // A server asked for JSON answers `{"text": ...}`; one that answers the
    // words alone is taken at its word.
    let heard = match serde_json::from_str::<Value>(&text) {
        Ok(v) if v.is_object() => match v["text"].as_str() {
            Some(t) => t.to_string(),
            None => {
                let short: String = text.chars().take(300).collect();
                return Err(format!("{url} answered no `text`: {short}"));
            }
        },
        _ => text,
    };
    Ok(heard.trim().to_string())
}

/// A text read aloud, written to a file. Answers the file's path.
pub fn speak(
    http: &ureq::Agent,
    base: &str,
    headers: &[(&str, String)],
    model: &str,
    text: &str,
    voice: Option<&str>,
    to: &Path,
) -> Result<String, String> {
    let url = format!("{base}/audio/speech");
    crate::net::guard(&url, crate::net::carries_a_key(headers))?;
    let mut body = json!({"model": model, "input": text, "response_format": "wav"});
    if let Some(v) = voice {
        body["voice"] = json!(v);
    }
    let body = body.to_string();
    let r = sent(&url, || {
        keyed(http.post(&url), headers)
            .set("content-type", "application/json")
            .send_string(&body)
            .map_err(Box::new)
    })?;
    let bytes = bytes_of(&url, r)?;
    kept(&bytes, to, true, &url)
}

/// What a text describes, drawn and written to a file. Answers its path.
pub fn draw(
    http: &ureq::Agent,
    base: &str,
    headers: &[(&str, String)],
    model: &str,
    prompt: &str,
    size: Option<&str>,
    to: &Path,
) -> Result<String, String> {
    let url = format!("{base}/images/generations");
    crate::net::guard(&url, crate::net::carries_a_key(headers))?;
    let mut body = json!({"model": model, "prompt": prompt, "n": 1});
    if let Some(s) = size {
        body["size"] = json!(s);
    }
    let body = body.to_string();
    // A picture of twenty steps takes minutes on a processor, and many on
    // a busy one: the request waits an hour before it gives up.
    let r = sent(&url, || {
        keyed(http.post(&url), headers)
            .timeout(std::time::Duration::from_secs(3600))
            .set("content-type", "application/json")
            .send_string(&body)
            .map_err(Box::new)
    })?;
    let text = r.into_string().map_err(|e| format!("{url}: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{url}: not JSON ({e})"))?;
    let first = &v["data"][0];
    // The picture itself, or where the service keeps it for a while.
    let bytes = if let Some(b64) = first["b64_json"].as_str() {
        decode64(b64).map_err(|e| format!("{url}: the picture is {e}"))?
    } else if let Some(at) = first["url"].as_str().filter(|u| u.starts_with("https://")) {
        bytes_of(at, sent(at, || http.get(at).call().map_err(Box::new))?)?
    } else {
        let short: String = text.chars().take(300).collect();
        return Err(format!("{url} answered no picture: {short}"));
    };
    kept(&bytes, to, false, &url)
}

/// Why a judge cannot be shown pictures (`ensure judge by vision "..." with
/// [frame]`), or None when it can. What can be sent: a picture to an agent
/// of the `anthropic` provider, or of the `openai` provider (any server of
/// that shape) that is not asked for its answers as JSON text. What cannot be
/// read by the policy's detectors is not sent where the policy masks or
/// denies anything to the model: a picture is not text to be masked.
pub fn cannot_see(f: &crate::ast::File, a: &crate::ast::AgentDecl) -> Option<String> {
    if a.does.is_some() {
        return Some(
            "it is a media model (`does:`), which does not judge a result in words".into(),
        );
    }
    let sees = (a.provider == "anthropic" || a.provider == "openai")
        && a.tool_calls.as_deref() != Some("json");
    if !sees {
        return Some(format!(
            "its provider (`{}`{}) cannot be sent pictures: only `anthropic` and `openai` agents can",
            a.provider,
            if a.tool_calls.as_deref() == Some("json") { ", `tool_calls: json`" } else { "" }
        ));
    }
    let masked = crate::data_policy::masked(f, &a.name);
    let denied = crate::data_policy::denied_to_model(f, a);
    if !masked.is_empty() || !denied.is_empty() {
        return Some(
            "its data policy masks or denies something to its model, and a picture cannot be read for it: it is not shown pictures".into(),
        );
    }
    None
}

/// What `with [...]` shows a judge, from the values it names: a picture (a
/// `Image` is the path of its file; a text that names a picture file; a `Url`
/// of one) is shown as it is; a text is not a picture and is said in words
/// (a transcript): handed back in `words`. A file that is not there, or not
/// a picture, is an error. `check_files` is false where nothing is sent (a
/// test), so that a test need not have the files.
pub fn shown(
    values: &[Value],
    root: Option<&Path>,
    check_files: bool,
) -> Result<(Vec<crate::host::Attachment>, Vec<String>), String> {
    let mut media = vec![];
    let mut words = vec![];
    for v in values {
        let Some(text) = v.as_str() else {
            return Err(format!(
                "`with` shows pictures and texts, and {} is neither",
                crate::expr::short(v, 60)
            ));
        };
        let is_url = text.starts_with("http://") || text.starts_with("https://");
        if is_url && named_as(text.split(['?', '#']).next().unwrap_or(text), &IMAGE) {
            media.push(crate::host::Attachment::Url(text.to_string()));
        } else if !is_url && named_as(text, &IMAGE) {
            let given = Path::new(text);
            let found = if given.is_file() {
                Some(given.to_path_buf())
            } else {
                root.map(|r| r.join(given)).filter(|p| p.is_file())
            };
            let name = given
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| text.to_string());
            match found {
                Some(path) => {
                    let bytes = std::fs::read(&path).map_err(|e| format!("{text}: {e}"))?;
                    match sniff(&bytes) {
                        Some((end, false)) => media.push(crate::host::Attachment::File {
                            name,
                            mime: match end {
                                "jpg" => "image/jpeg".into(),
                                e => format!("image/{e}"),
                            },
                            bytes,
                        }),
                        _ => {
                            return Err(format!(
                                "`{text}` is not a picture: its first bytes say otherwise"
                            ))
                        }
                    }
                }
                None if check_files => {
                    return Err(format!("`with` names {text}, and there is no such file"))
                }
                None => media.push(crate::host::Attachment::File {
                    name,
                    mime: "image/png".into(),
                    bytes: vec![],
                }),
            }
        } else if named_as(text, &AUDIO) {
            return Err(format!(
                "`with` names {text}, a recording: a judge is shown pictures and words, not sound. Show what it says as a text"
            ));
        } else {
            words.push(text.to_string());
        }
    }
    Ok((media, words))
}
