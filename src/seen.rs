//! What a model is shown besides words: the files a task reads (`reads:`),
//! and the files a tool, a workflow or a model hands back inside an agent's
//! loop, so that the model sees what it was given and what it just made.
//!
//! A file is a value like a text: the path of the file (or the address of
//! one). What its first bytes say it is decides how it is shown, and what
//! the agent's provider takes decides whether it goes as itself or in
//! another form:
//!
//! | file        | anthropic                | openai                         | http (`takes:`)   | words only (local, `tool_calls: json`, http without `takes:`) |
//! |-------------|--------------------------|--------------------------------|-------------------|---------------------|
//! | picture     | image block              | `image_url`                    | in `files`        | the path alone      |
//! | PDF         | document block           | `file` part (OpenAI's own API) | in `files`        | its text            |
//! | office file | its text                 | its text                       | its text          | its text            |
//! | text file   | its text                 | its text                       | its text          | its text            |
//! | recording   | transcript (`hears:`)    | `input_audio` (`takes: [audio]`), else transcript | in `files` | transcript (`hears:`), else the path |
//! | video       | stills (ffmpeg) + sound transcript (`hears:`) | the same      | in `files` (`takes: [video]`) | sound transcript (`hears:`) |
//! | 3D model    | a description and its text form | the same                | the same          | the same            |
//! | other bytes | refused                  | refused                        | refused           | refused             |
//!
//! A file is read from where the engine was started or from the program's
//! folder; what the engine writes (stills, converted recordings, what a tool
//! answered as a file) goes under `out/files/` beside the program (or
//! `LEASH_OUT`), named by what it holds. The journal names each file shown,
//! with its path, type, size and digest, never its bytes.

use crate::ast::{AgentDecl, File as Program};
use crate::host::Attachment;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// How a video's file may end.
pub const VIDEO: [&str; 8] = ["mp4", "mov", "webm", "mkv", "avi", "m4v", "mpeg", "mpg"];
/// How a document's file may end: a PDF, an office file, a file of text.
pub const DOCUMENT: [&str; 26] = [
    "pdf", "docx", "xlsx", "pptx", "odt", "ods", "odp", "doc", "xls", "ppt", "rtf", "txt", "md",
    "markdown", "csv", "tsv", "json", "jsonl", "html", "htm", "xml", "yaml", "yml", "toml", "log",
    "tex",
];
/// How a 3D model's file may end.
pub const MODEL3D: [&str; 8] = ["gltf", "glb", "obj", "stl", "ply", "usdz", "usda", "usd"];

/// What `takes:` may list: what a model can be sent as the file itself.
pub const TAKES: [&str; 4] = ["image", "pdf", "audio", "video"];

/// What one file may weigh to be shown, unless the agent says
/// (`max_file:`), and what the files of one turn may weigh together
/// (`max_turn_files:`).
pub const MOST_FILE: u64 = 20 * 1024 * 1024;
pub const MOST_TURN: u64 = 32 * 1024 * 1024;
/// The most text a file is shown as: past it, the text is cut and says so.
const MOST_WORDS: usize = 200_000;
/// The most stills a video is shown as.
const MOST_FRAMES: usize = 8;

/// Whether a text is the path of a file (`File`): one line, a name that is
/// not a folder's.
pub fn a_path(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && !s.chars().any(|c| c.is_control())
        && !s.ends_with(['/', '\\'])
}

/// `"20 MB"`, `"512KB"`, `"1 GB"`, `"900 B"`: a size, in bytes.
pub fn bytes_said(s: &str) -> Option<u64> {
    let s = s.trim();
    let at = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let n: u64 = s[..at].parse().ok()?;
    let unit = s[at..].trim().to_ascii_uppercase();
    let times = match unit.as_str() {
        "" | "B" => 1,
        "KB" => 1024,
        "MB" => 1024 * 1024,
        "GB" => 1024 * 1024 * 1024,
        _ => return None,
    };
    (n > 0).then_some(n * times)
}

/// A size as people read it.
pub fn size_text(n: u64) -> String {
    match n {
        n if n >= 1024 * 1024 => format!("{:.1} MB", n as f64 / (1024.0 * 1024.0)),
        n if n >= 1024 => format!("{:.1} KB", n as f64 / 1024.0),
        n => format!("{n} bytes"),
    }
}

/// The SHA-256 of some bytes, in hex.
pub fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What a file is, for showing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Audio,
    Video,
    Pdf,
    /// A Word, Excel, PowerPoint or OpenDocument file.
    Office,
    Text,
    Model3D,
    Other,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Image => "a picture",
            Kind::Audio => "a recording",
            Kind::Video => "a video",
            Kind::Pdf => "a PDF",
            Kind::Office => "an office document",
            Kind::Text => "a text file",
            Kind::Model3D => "a 3D model",
            Kind::Other => "a file",
        }
    }
}

fn ending(name: &str) -> String {
    let name = name.split(['?', '#']).next().unwrap_or(name);
    match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() && !end.contains(['/', '\\']) => {
            end.to_ascii_lowercase()
        }
        _ => String::new(),
    }
}

/// What a file is, by its first bytes, then by its name; and its media
/// type.
pub fn what(name: &str, bytes: &[u8]) -> (Kind, String) {
    let at = |from: usize, what: &[u8]| bytes.get(from..from + what.len()) == Some(what);
    let end = ending(name);
    let own = |k: Kind, m: &str| (k, m.to_string());
    if let Some((e, audio)) = crate::media::sniff(bytes) {
        return match (e, audio) {
            ("jpg", _) => own(Kind::Image, "image/jpeg"),
            ("mp3", _) => own(Kind::Audio, "audio/mpeg"),
            ("wav", _) => own(Kind::Audio, "audio/wav"),
            (e, true) => (Kind::Audio, format!("audio/{e}")),
            (e, false) => (Kind::Image, format!("image/{e}")),
        };
    }
    if at(4, b"ftyp") {
        return if at(8, b"M4A ") || end == "m4a" {
            own(Kind::Audio, "audio/mp4")
        } else if at(8, b"qt  ") || end == "mov" {
            own(Kind::Video, "video/quicktime")
        } else if at(8, b"heic") || at(8, b"heix") || at(8, b"avif") {
            own(
                Kind::Image,
                if at(8, b"avif") {
                    "image/avif"
                } else {
                    "image/heic"
                },
            )
        } else {
            own(Kind::Video, "video/mp4")
        };
    }
    if at(0, b"\x1a\x45\xdf\xa3") {
        return match end.as_str() {
            "weba" => own(Kind::Audio, "audio/webm"),
            "mkv" => own(Kind::Video, "video/x-matroska"),
            _ => own(Kind::Video, "video/webm"),
        };
    }
    if at(0, b"RIFF") && at(8, b"AVI ") {
        return own(Kind::Video, "video/x-msvideo");
    }
    if at(0, b"\x00\x00\x01\xba") || at(0, b"\x00\x00\x01\xb3") {
        return own(Kind::Video, "video/mpeg");
    }
    if at(0, b"%PDF-") {
        return own(Kind::Pdf, "application/pdf");
    }
    if at(0, b"glTF") {
        return own(Kind::Model3D, "model/gltf-binary");
    }
    if at(0, b"PXR-USDC") {
        return own(Kind::Model3D, "model/vnd.usd");
    }
    if at(0, b"PK\x03\x04") {
        return match end.as_str() {
            "docx" => own(
                Kind::Office,
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            ),
            "xlsx" => own(
                Kind::Office,
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ),
            "pptx" => own(
                Kind::Office,
                "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            ),
            "odt" => own(Kind::Office, "application/vnd.oasis.opendocument.text"),
            "ods" => own(
                Kind::Office,
                "application/vnd.oasis.opendocument.spreadsheet",
            ),
            "odp" => own(
                Kind::Office,
                "application/vnd.oasis.opendocument.presentation",
            ),
            "usdz" => own(Kind::Model3D, "model/vnd.usdz+zip"),
            _ => own(Kind::Other, "application/zip"),
        };
    }
    if at(0, b"\xd0\xcf\x11\xe0") {
        return own(Kind::Office, "application/x-ole-storage");
    }
    if at(0, b"ply\n") || at(0, b"ply\r\n") {
        return own(Kind::Model3D, "model/x-ply");
    }
    // Formats with no mark of their own, known by their name.
    match end.as_str() {
        "stl" => return own(Kind::Model3D, "model/stl"),
        "obj" if std::str::from_utf8(bytes).is_ok() => return own(Kind::Model3D, "model/obj"),
        "gltf" if std::str::from_utf8(bytes).is_ok() => {
            return own(Kind::Model3D, "model/gltf+json")
        }
        "usda" | "usd" if at(0, b"#usda") => return own(Kind::Model3D, "model/vnd.usda"),
        _ => {}
    }
    if !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
        let mime = match end.as_str() {
            "md" | "markdown" => "text/markdown",
            "csv" => "text/csv",
            "tsv" => "text/tab-separated-values",
            "json" | "jsonl" => "application/json",
            "html" | "htm" => "text/html",
            "xml" => "application/xml",
            "yaml" | "yml" => "application/yaml",
            "rtf" => "application/rtf",
            _ => "text/plain",
        };
        return own(Kind::Text, mime);
    }
    own(Kind::Other, "application/octet-stream")
}

/// The ending a file of this media type is written under.
fn ending_of(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "audio/wav" => "wav",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "audio/flac" => "flac",
        "audio/mp4" => "m4a",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "application/pdf" => "pdf",
        "model/gltf-binary" => "glb",
        "model/gltf+json" => "gltf",
        "model/stl" => "stl",
        "model/obj" => "obj",
        "model/x-ply" => "ply",
        "model/vnd.usdz+zip" => "usdz",
        "text/markdown" => "md",
        "text/csv" => "csv",
        "application/json" => "json",
        "text/html" => "html",
        "text/plain" => "txt",
        "application/zip" => "zip",
        "application/gzip" | "application/x-gzip" => "gz",
        "application/x-tar" => "tar",
        "application/zstd" => "zst",
        "application/x-bzip2" => "bz2",
        "application/x-xz" => "xz",
        "application/x-7z-compressed" => "7z",
        "application/xml" | "text/xml" => "xml",
        "application/yaml" => "yaml",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        _ => "bin",
    }
}

/// Where the engine writes the files it makes or is handed: `files/` under
/// `LEASH_OUT`, or under `out/` beside the program.
pub fn out_dir(root: Option<&Path>) -> PathBuf {
    let base = match std::env::var_os("LEASH_OUT").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => root.unwrap_or(Path::new(".")).join("out"),
    };
    base.join("files")
}

/// Bytes kept as a file under `out/files/`, named by what they hold: the
/// same bytes are the same file, however often they come. `mime` is what
/// the sender said they are; their first bytes are believed first.
pub fn keep(root: Option<&Path>, label: &str, bytes: &[u8], mime: &str) -> Result<String, String> {
    let dir = out_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dir = dir.canonicalize().unwrap_or(dir);
    let (_, sniffed) = what("", bytes);
    let end = match ending_of(&sniffed) {
        "bin" | "txt" => match ending_of(mime) {
            "bin" => ending_of(&sniffed),
            e => e,
        },
        e => e,
    };
    let safe: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    let safe = safe.trim_matches('-');
    let digest = sha256(bytes);
    let name = if safe.is_empty() {
        format!("{}.{end}", &digest[..16])
    } else {
        format!("{safe}-{}.{end}", &digest[..16])
    };
    let path = dir.join(name);
    if !path.is_file() {
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(path.to_string_lossy().to_string())
}

// ------------------------------------------------------------ providers

/// What a model can be sent as the file itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Takes {
    pub image: bool,
    pub pdf: bool,
    pub audio: bool,
    pub video: bool,
}

impl Takes {
    fn of(words: &[String]) -> Takes {
        let has = |w: &str| words.iter().any(|x| x == w);
        Takes {
            image: has("image"),
            pdf: has("pdf"),
            audio: has("audio"),
            video: has("video"),
        }
    }
}

/// How far a model can be shown a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Sent files: those it takes as themselves, the rest in another form.
    Files(Takes),
    /// Sent words only: a file is shown by its text, where it has one.
    Words,
    /// Nothing: the path alone (a `remote` agent, a model that hears,
    /// speaks or draws).
    Nothing,
}

/// What each provider can be sent as the file itself, whatever the agent
/// says (`takes:` lists no more).
pub fn can_take(provider: &str) -> &'static [&'static str] {
    match provider {
        "anthropic" => &["image", "pdf"],
        "openai" => &["image", "pdf", "audio"],
        "http" => &["image", "pdf", "audio", "video"],
        _ => &[],
    }
}

/// What an agent's model takes as the file itself when the agent does not
/// say: pictures and PDFs for `anthropic`; pictures for `openai`, and PDFs
/// too on OpenAI's own service; nothing for `http`.
pub fn takes(a: &AgentDecl) -> Takes {
    if let Some(words) = &a.takes {
        return Takes::of(words);
    }
    match a.provider.as_str() {
        "anthropic" => Takes {
            image: true,
            pdf: true,
            ..Default::default()
        },
        "openai" => Takes {
            image: true,
            pdf: a
                .url
                .as_deref()
                .is_none_or(|u| u.contains("//api.openai.com")),
            ..Default::default()
        },
        _ => Takes::default(),
    }
}

/// How far an agent's model is shown the files its task gives it.
pub fn reach(f: &Program, a: &AgentDecl) -> Reach {
    if a.does.is_some() {
        return Reach::Nothing;
    }
    match a.provider.as_str() {
        "remote" => Reach::Nothing,
        "anthropic" | "openai" | "http" if a.tool_calls.as_deref() != Some("json") => {
            // A picture cannot be masked: under a policy that masks or
            // denies something to the model, a file is shown as words,
            // which are masked as any.
            let masked = !crate::data_policy::masked(f, &a.name).is_empty()
                || !crate::data_policy::denied_to_model(f, a).is_empty();
            let t = takes(a);
            if masked || t == Takes::default() {
                Reach::Words
            } else {
                Reach::Files(t)
            }
        }
        _ => Reach::Words,
    }
}

/// The most one file may weigh to be sent as itself to this provider.
fn provider_most(provider: &str, kind: Kind) -> Option<u64> {
    const MB: u64 = 1024 * 1024;
    match (provider, kind) {
        ("anthropic", Kind::Image) => Some(5 * MB),
        ("anthropic", Kind::Pdf) => Some(32 * MB),
        ("openai", Kind::Image) => Some(20 * MB),
        ("openai", Kind::Pdf) => Some(32 * MB),
        ("openai", Kind::Audio) => Some(20 * MB),
        _ => None,
    }
}

/// The picture formats every provider that sees takes.
fn plain_picture(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    )
}

// ------------------------------------------------------------ showing

/// What a model is shown of a set of files: what goes as itself, what goes
/// as words, and the record of each.
#[derive(Debug, Default)]
pub struct Shown {
    pub media: Vec<Attachment>,
    /// The files shown as text: their heading, then their text.
    pub words: Vec<(String, String)>,
    /// One record a file: `name`, `path`, `mime`, `size`, `sha256`, `shown_as`.
    pub files: Vec<Value>,
    /// What could not be shown, said for the model (a tool's answer only).
    pub unshown: Vec<String>,
}

impl Shown {
    /// The names of what went as itself, for the journal's `media`.
    pub fn names(&self) -> Vec<String> {
        self.media.iter().map(|m| m.name().to_string()).collect()
    }
    pub fn is_empty(&self) -> bool {
        self.media.is_empty() && self.words.is_empty()
    }
    /// The words, as one text for the model.
    pub fn text(&self) -> String {
        self.words
            .iter()
            .map(|(head, body)| format!("--- {head} ---\n{body}\n--- end of the file ---"))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// Who writes down a recording, when there is one to: the path of the
/// recording in, its words out.
pub type Hear<'h> = &'h mut dyn FnMut(&Path) -> Result<String, String>;

/// What is needed to show files to one agent.
pub struct Showing<'h> {
    pub reach: Reach,
    pub provider: String,
    pub most_file: u64,
    pub most_turn: u64,
    pub root: Option<PathBuf>,
    /// Whether files must be there (false in a test, which need not have them).
    pub check_files: bool,
    /// The agent named by `hears:`, ready to be asked.
    pub hear: Option<Hear<'h>>,
    /// Paths may only be under these (a tool's answer); empty: anywhere.
    pub within: Vec<PathBuf>,
    /// The kinds shown; the others are left as paths (a tool's answer is
    /// not read out when it names a file of text).
    pub skip_text: bool,
}

impl<'h> Showing<'h> {
    pub fn for_agent(f: &Program, a: &AgentDecl, check_files: bool) -> Showing<'h> {
        Showing {
            reach: reach(f, a),
            provider: a.provider.clone(),
            most_file: a.max_file.unwrap_or(MOST_FILE),
            most_turn: a.max_turn_files.unwrap_or(MOST_TURN),
            root: f.root.clone(),
            check_files,
            hear: None,
            within: vec![],
            skip_text: false,
        }
    }

    fn takes(&self) -> Takes {
        match self.reach {
            Reach::Files(t) => t,
            _ => Takes::default(),
        }
    }

    /// Show each value (a path or an address) as far as the model can be
    /// shown it. Err: a file that cannot be shown, and says why.
    pub fn show(&mut self, values: &[String]) -> Result<Shown, String> {
        let mut out = Shown::default();
        if self.reach == Reach::Nothing {
            return Ok(out);
        }
        for v in values {
            self.one(v, &mut out)?;
        }
        let sent: u64 = out
            .media
            .iter()
            .map(|m| match m {
                Attachment::File { bytes, .. } => bytes.len() as u64,
                Attachment::Url(_) => 0,
            })
            .sum();
        if sent > self.most_turn {
            return Err(format!(
                "the files shown in one turn come to {}, more than the {} an agent is shown at once (`max_turn_files`)",
                size_text(sent),
                size_text(self.most_turn)
            ));
        }
        Ok(out)
    }

    fn one(&mut self, v: &str, out: &mut Shown) -> Result<(), String> {
        let is_url = v.starts_with("http://") || v.starts_with("https://");
        let name = Path::new(v.split(['?', '#']).next().unwrap_or(v))
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| v.to_string());
        if is_url {
            // Fetched by the provider: a picture, or a PDF for Anthropic.
            let end = ending(v);
            let t = self.takes();
            let as_itself = (t.image && crate::media::IMAGE.contains(&end.as_str()))
                || (t.pdf && end == "pdf" && self.provider == "anthropic");
            if as_itself {
                out.media.push(Attachment::Url(v.to_string()));
                out.files
                    .push(json!({"name": name, "url": v, "shown_as": "address"}));
            }
            return Ok(());
        }
        let given = Path::new(v);
        let found = if given.is_file() {
            Some(given.to_path_buf())
        } else {
            self.root
                .as_ref()
                .map(|r| r.join(given))
                .filter(|p| p.is_file())
        };
        let Some(path) = found else {
            if self.check_files {
                return Err(format!("`{v}` names no file"));
            }
            // Where nothing is sent (a test), a picture need not be there.
            if self.takes().image && crate::media::named_as(v, &crate::media::IMAGE) {
                out.media.push(Attachment::File {
                    name,
                    mime: "image/png".into(),
                    bytes: vec![],
                });
            }
            return Ok(());
        };
        if !self.within.is_empty() {
            let real = path.canonicalize().unwrap_or(path.clone());
            if !self.within.iter().any(|w| real.starts_with(w)) {
                return Ok(());
            }
        }
        let weight = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if weight > self.most_file {
            return Err(format!(
                "`{name}` weighs {}, more than the {} a file shown to a model may (`max_file`)",
                size_text(weight),
                size_text(self.most_file)
            ));
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("`{v}`: {e}"))?;
        let (kind, mime) = what(&name, &bytes);
        if self.skip_text && kind == Kind::Text {
            return Ok(());
        }
        let mut record = json!({
            "name": name,
            "path": path.to_string_lossy(),
            "mime": mime,
            "size": bytes.len(),
            "sha256": sha256(&bytes),
        });
        let shown_as = self.as_kind(kind, &mime, &name, &path, bytes, out)?;
        record["shown_as"] = json!(shown_as);
        out.files.push(record);
        Ok(())
    }

    fn too_big(&self, kind: Kind, name: &str, n: usize) -> Result<(), String> {
        match provider_most(&self.provider, kind) {
            Some(most) if n as u64 > most => Err(format!(
                "`{name}` weighs {}, more than the {} the `{}` provider takes for {}",
                size_text(n as u64),
                size_text(most),
                self.provider,
                kind.word()
            )),
            _ => Ok(()),
        }
    }

    fn words(&self, out: &mut Shown, head: String, text: String) {
        let mut text = text;
        let n = text.chars().count();
        if n > MOST_WORDS {
            text = text.chars().take(MOST_WORDS).collect();
            text.push_str(&format!("\n(cut here: {} more characters)", n - MOST_WORDS));
        }
        out.words.push((head, text));
    }

    #[allow(clippy::too_many_arguments)]
    fn as_kind(
        &mut self,
        kind: Kind,
        mime: &str,
        name: &str,
        path: &Path,
        bytes: Vec<u8>,
        out: &mut Shown,
    ) -> Result<&'static str, String> {
        let t = self.takes();
        let head = format!("{name} ({mime}, {})", size_text(bytes.len() as u64));
        match kind {
            Kind::Image if t.image => {
                let (mime, bytes) = if plain_picture(mime) {
                    (mime.to_string(), bytes)
                } else {
                    let png = ffmpeg_to(path, "png", &[], self.root.as_deref()).map_err(|e| {
                        format!("`{name}` is {mime}, which no provider takes as it is, and it could not be made a PNG: {e}")
                    })?;
                    ("image/png".to_string(), png)
                };
                self.too_big(Kind::Image, name, bytes.len())?;
                out.media.push(Attachment::File {
                    name: name.to_string(),
                    mime,
                    bytes,
                });
                Ok("image")
            }
            // A picture is not words: the path alone, as ever.
            Kind::Image => Ok("path"),
            Kind::Pdf if t.pdf => {
                self.too_big(Kind::Pdf, name, bytes.len())?;
                out.media.push(Attachment::File {
                    name: name.to_string(),
                    mime: mime.to_string(),
                    bytes,
                });
                Ok("document")
            }
            Kind::Pdf => {
                let text = crate::files::pdf_text(name, &bytes)?;
                self.words(out, head, text);
                Ok("text")
            }
            Kind::Office => {
                let text = office_text(name, &bytes)?;
                self.words(out, head, text);
                Ok("text")
            }
            Kind::Text => {
                let text = String::from_utf8_lossy(&bytes).to_string();
                self.words(out, head, text);
                Ok("text")
            }
            Kind::Model3D => {
                let (about, form) = model_text(name, &bytes)?;
                let text = match form {
                    Some(f) => format!("{about}\n\nThe file as text:\n{f}"),
                    None => about,
                };
                self.words(out, head, text);
                Ok("description")
            }
            Kind::Audio if t.audio => {
                let (mime, bytes) = if self.provider == "openai"
                    && !matches!(mime, "audio/wav" | "audio/mpeg")
                {
                    // Chat completions take WAV and MP3.
                    match ffmpeg_to(path, "wav", &["-ac", "1", "-ar", "16000"], self.root.as_deref()) {
                        Ok(wav) => ("audio/wav".to_string(), wav),
                        Err(e) => match self.hear.as_mut() {
                            Some(hear) => {
                                let said = hear(path)?;
                                self.words(out, format!("{head}, what it says"), said);
                                return Ok("transcript");
                            }
                            None => return Err(format!(
                                "`{name}` is {mime}; the `openai` provider takes WAV and MP3, and it could not be made a WAV ({e}): give the agent `hears:` a model that writes down speech"
                            )),
                        },
                    }
                } else {
                    (mime.to_string(), bytes)
                };
                self.too_big(Kind::Audio, name, bytes.len())?;
                out.media.push(Attachment::File {
                    name: name.to_string(),
                    mime,
                    bytes,
                });
                Ok("audio")
            }
            Kind::Audio => match self.hear.as_mut() {
                Some(hear) => {
                    let said = hear(path)?;
                    self.words(out, format!("{head}, what it says"), said);
                    Ok("transcript")
                }
                None if matches!(self.reach, Reach::Files(_)) => Err(format!(
                    "`{name}` is a recording, which the `{}` provider is not sent: give the agent `hears:` a model that writes down speech{}",
                    self.provider,
                    if can_take(&self.provider).contains(&"audio") {
                        ", or `takes: [audio]` if its model hears"
                    } else {
                        ""
                    }
                )),
                None => Ok("path"),
            },
            Kind::Video if t.video => {
                out.media.push(Attachment::File {
                    name: name.to_string(),
                    mime: mime.to_string(),
                    bytes,
                });
                Ok("video")
            }
            Kind::Video => {
                let mut shown = vec![];
                if t.image {
                    let frames = stills(path, self.root.as_deref()).map_err(|e| {
                        format!("`{name}` is a video, shown as stills taken by ffmpeg, and {e}")
                    })?;
                    let n = frames.len();
                    for (i, png) in frames.into_iter().enumerate() {
                        self.too_big(Kind::Image, name, png.len())?;
                        out.media.push(Attachment::File {
                            name: format!("{name}#{}of{n}", i + 1),
                            mime: "image/png".into(),
                            bytes: png,
                        });
                    }
                    shown.push("frames");
                }
                if self.hear.is_some() {
                    if let Ok(wav) = ffmpeg_to(path, "wav", &["-vn", "-ac", "1", "-ar", "16000"], self.root.as_deref()) {
                        let kept = keep(self.root.as_deref(), "sound", &wav, "audio/wav")?;
                        if let Some(hear) = self.hear.as_mut() {
                            let said = hear(Path::new(&kept))?;
                            self.words(out, format!("{head}, what is said in it"), said);
                            shown.push("transcript");
                        }
                    }
                }
                match shown.as_slice() {
                    [] if matches!(self.reach, Reach::Files(_)) => Err(format!(
                        "`{name}` is a video, and the agent is sent neither pictures (`takes`) nor what is said (`hears:`)"
                    )),
                    [] => Ok("path"),
                    [one] => Ok(one),
                    _ => Ok("frames+transcript"),
                }
            }
            Kind::Other => Err(format!(
                "`{name}` is {mime}: a model is shown pictures, recordings, videos, documents (PDF, office, text) and 3D models, and its bytes are none of these"
            )),
        }
    }
}

// ------------------------------------------------------------ ffmpeg

/// Whether ffmpeg can be run here.
pub fn has_ffmpeg() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// A file made into another by ffmpeg, its bytes read back.
fn ffmpeg_to(
    path: &Path,
    ending: &str,
    args: &[&str],
    root: Option<&Path>,
) -> Result<Vec<u8>, String> {
    if !has_ffmpeg() {
        return Err("ffmpeg is not on PATH".into());
    }
    let dir = out_dir(root).join("work");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let to = dir.join(format!(
        "{}-{}.{ending}",
        std::process::id(),
        &sha256(path.to_string_lossy().as_bytes())[..12]
    ));
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-v", "error", "-y", "-i"])
        .arg(path)
        .args(args)
        .arg(&to);
    let done = cmd.output().map_err(|e| format!("ffmpeg: {e}"))?;
    let bytes = std::fs::read(&to);
    let _ = std::fs::remove_file(&to);
    if !done.status.success() {
        let said: String = String::from_utf8_lossy(&done.stderr)
            .chars()
            .take(300)
            .collect();
        return Err(format!("ffmpeg: {}", said.trim()));
    }
    bytes.map_err(|e| format!("ffmpeg wrote nothing: {e}"))
}

/// How long a video lasts, in seconds, as ffprobe says.
fn duration(path: &Path) -> Option<f64> {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(path)
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// Stills of a video, evenly spread: one a second, eight at most, each at
/// most 1024 points wide, as PNG.
fn stills(path: &Path, root: Option<&Path>) -> Result<Vec<Vec<u8>>, String> {
    if !has_ffmpeg() {
        return Err("ffmpeg is not on PATH: install ffmpeg, or give the agent a model that takes video (`takes: [video]`)".into());
    }
    let secs = duration(path).filter(|d| *d > 0.0).unwrap_or(1.0);
    let n = (secs.ceil() as usize).clamp(1, MOST_FRAMES);
    let mut frames = vec![];
    for i in 0..n {
        let at = format!("{:.3}", secs * (i as f64 + 0.5) / n as f64);
        let png = ffmpeg_still(path, &at, root)?;
        frames.push(png);
    }
    Ok(frames)
}

fn ffmpeg_still(path: &Path, at: &str, root: Option<&Path>) -> Result<Vec<u8>, String> {
    let dir = out_dir(root).join("work");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let to = dir.join(format!(
        "{}-{}.png",
        std::process::id(),
        &sha256(format!("{}@{at}", path.display()).as_bytes())[..12]
    ));
    let done = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-ss", at, "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", "scale='min(1024,iw)':-2"])
        .arg(&to)
        .output()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    let bytes = std::fs::read(&to);
    let _ = std::fs::remove_file(&to);
    if !done.status.success() {
        let said: String = String::from_utf8_lossy(&done.stderr)
            .chars()
            .take(300)
            .collect();
        return Err(format!("ffmpeg could not take a still: {}", said.trim()));
    }
    bytes.map_err(|_| "ffmpeg took no still (a video with no picture?)".to_string())
}

// ------------------------------------------------------------ office

/// The text of an office file: Word and OpenDocument text by paragraph,
/// Excel and OpenDocument sheets by row (cells apart by tabs), PowerPoint
/// and OpenDocument slides one after the other.
pub fn office_text(name: &str, bytes: &[u8]) -> Result<String, String> {
    use std::io::Read;
    if bytes.starts_with(b"\xd0\xcf\x11\xe0") {
        return Err(format!(
            "`{name}` is an office file of the old binary kind (.doc, .xls, .ppt), which cannot be read: save it as .docx, .xlsx, .pptx or PDF"
        ));
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("`{name}`: not an office file ({e})"))?;
    let mut read = |n: &str| -> Option<String> {
        let mut s = String::new();
        zip.by_name(n).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let names: Vec<String> = {
        let z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        z.file_names()
            .filter_map(|n| n.ok())
            .map(|n| n.to_string())
            .collect()
    };
    let numbered = |prefix: &str| {
        let mut v: Vec<(u32, String)> = names
            .iter()
            .filter_map(|n| {
                let rest = n.strip_prefix(prefix)?.strip_suffix(".xml")?;
                rest.parse().ok().map(|i| (i, n.clone()))
            })
            .collect();
        v.sort();
        v.into_iter().map(|(_, n)| n).collect::<Vec<_>>()
    };
    let text = if let Some(doc) = read("word/document.xml") {
        xml_text(&doc, &["w:p"], &["w:tab"], "w:t")
    } else if read("xl/workbook.xml").is_some() {
        let shared: Vec<String> = read("xl/sharedStrings.xml")
            .map(|x| {
                x.split("<si>")
                    .skip(1)
                    .map(|si| xml_text(si.split("</si>").next().unwrap_or(""), &[], &[], "t"))
                    .collect()
            })
            .unwrap_or_default();
        let mut out = vec![];
        for (i, sheet) in numbered("xl/worksheets/sheet").iter().enumerate() {
            let Some(x) = read(sheet) else { continue };
            out.push(format!("Sheet {}:", i + 1));
            for row in x.split("<row").skip(1) {
                let row = row.split("</row>").next().unwrap_or("");
                let mut cells = vec![];
                for c in row.split("<c ").skip(1) {
                    let (attrs, body) = c.split_once('>').unwrap_or((c, ""));
                    let value = between(body, "<v>", "</v>").unwrap_or_default();
                    let cell = if attrs.contains("t=\"s\"") {
                        value
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared.get(i).cloned())
                            .unwrap_or_default()
                    } else if attrs.contains("t=\"inlineStr\"") {
                        xml_text(body, &[], &[], "t")
                    } else {
                        unescape(&value)
                    };
                    cells.push(cell);
                }
                out.push(cells.join("\t"));
            }
        }
        out.join("\n")
    } else if read("ppt/presentation.xml").is_some() {
        let mut out = vec![];
        for (i, slide) in numbered("ppt/slides/slide").iter().enumerate() {
            let Some(x) = read(slide) else { continue };
            out.push(format!(
                "Slide {}:\n{}",
                i + 1,
                xml_text(&x, &["a:p"], &[], "a:t")
            ));
        }
        out.join("\n\n")
    } else if let Some(content) = read("content.xml") {
        // OpenDocument: every element's text, paragraphs and rows apart.
        strip_xml(
            &content,
            &["text:p", "text:h", "table:table-row"],
            &["table:table-cell"],
        )
    } else {
        return Err(format!(
            "`{name}`: an archive that is no office file this engine reads"
        ));
    };
    Ok(text.trim().to_string())
}

fn between(s: &str, a: &str, b: &str) -> Option<String> {
    let from = s.find(a)? + a.len();
    let to = s[from..].find(b)? + from;
    Some(s[from..to].to_string())
}

fn unescape(t: &str) -> String {
    t.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The text inside the `text` elements of some XML, a line break after
/// each `breaks` element and a tab for each `tabs` one.
fn xml_text(xml: &str, breaks: &[&str], tabs: &[&str], text: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        let Some(j) = rest[i..].find('>') else { break };
        let tag = &rest[i + 1..i + j];
        let after = &rest[i + j + 1..];
        let name = tag.split([' ', '/']).next().unwrap_or("");
        if name == text && !tag.ends_with('/') {
            let close = format!("</{text}>");
            let end = after.find(&close).unwrap_or(after.len());
            out.push_str(&unescape(&after[..end]));
            rest = &after[end..];
            continue;
        }
        if tabs.contains(&name) {
            out.push('\t');
        }
        if let Some(closed) = tag.strip_prefix('/') {
            if breaks.contains(&closed) {
                out.push('\n');
            }
        }
        rest = after;
    }
    out.trim_end().to_string()
}

/// Every text of some XML, its tags dropped.
fn strip_xml(xml: &str, breaks: &[&str], tabs: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        out.push_str(&unescape(&rest[..i]));
        let Some(j) = rest[i..].find('>') else { break };
        let tag = &rest[i + 1..i + j];
        if let Some(closed) = tag.strip_prefix('/') {
            if breaks.contains(&closed) {
                out.push('\n');
            }
            if tabs.contains(&closed) {
                out.push('\t');
            }
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(&unescape(rest));
    out
}

// ------------------------------------------------------------ 3D models

/// The bounds of points, as they come.
#[derive(Default)]
struct Bounds {
    n: u64,
    min: [f64; 3],
    max: [f64; 3],
}

impl Bounds {
    fn add(&mut self, p: [f64; 3]) {
        if p.iter().any(|x| !x.is_finite()) {
            return;
        }
        if self.n == 0 {
            self.min = p;
            self.max = p;
        } else {
            for (i, v) in p.iter().enumerate() {
                self.min[i] = self.min[i].min(*v);
                self.max[i] = self.max[i].max(*v);
            }
        }
        self.n += 1;
    }
    fn said(&self) -> String {
        if self.n == 0 {
            return String::new();
        }
        let f = |x: f64| {
            let s = format!("{x:.4}");
            let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
            if s == "-0" {
                "0".to_string()
            } else {
                s
            }
        };
        format!(
            "; bounds x {}..{}, y {}..{}, z {}..{} (size {} x {} x {}, in the file's units)",
            f(self.min[0]),
            f(self.max[0]),
            f(self.min[1]),
            f(self.max[1]),
            f(self.min[2]),
            f(self.max[2]),
            f(self.max[0] - self.min[0]),
            f(self.max[1] - self.min[1]),
            f(self.max[2] - self.min[2]),
        )
    }
}

fn three(words: &mut dyn Iterator<Item = &str>) -> Option<[f64; 3]> {
    let x = words.next()?.parse().ok()?;
    let y = words.next()?.parse().ok()?;
    let z = words.next()?.parse().ok()?;
    Some([x, y, z])
}

/// What a 3D model is, worked out by the engine (its meshes, vertices,
/// faces and bounds), and its text form where it has one (glTF's JSON, OBJ,
/// ASCII STL and PLY, USDA). No renderer is run: a model is shown the
/// numbers and the text, not a picture.
pub fn model_text(name: &str, bytes: &[u8]) -> Result<(String, Option<String>), String> {
    let end = ending(name);
    let text = std::str::from_utf8(bytes).ok();
    if bytes.starts_with(b"glTF") {
        // GLB: a header, then a JSON chunk, then the binary one.
        let len = |at: usize| {
            bytes
                .get(at..at + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        };
        let json_len = len(12).ok_or_else(|| format!("`{name}`: a GLB cut short"))?;
        if bytes.get(16..20) != Some(b"JSON") || bytes.len() < 20 + json_len {
            return Err(format!("`{name}`: a GLB whose first chunk is not its JSON"));
        }
        let j = std::str::from_utf8(&bytes[20..20 + json_len])
            .map_err(|_| format!("`{name}`: a GLB whose JSON is not text"))?;
        let v: Value = serde_json::from_str(j.trim_end_matches(['\0', ' ']))
            .map_err(|e| format!("`{name}`: {e}"))?;
        return Ok((
            gltf_about(name, "glTF binary (GLB)", &v),
            Some(gltf_form(&v)),
        ));
    }
    if end == "gltf" {
        let v: Value =
            serde_json::from_slice(bytes).map_err(|e| format!("`{name}`: not glTF JSON ({e})"))?;
        return Ok((gltf_about(name, "glTF", &v), Some(gltf_form(&v))));
    }
    if bytes.starts_with(b"ply") {
        let head_end = bytes
            .windows(10)
            .position(|w| w == b"end_header")
            .ok_or_else(|| format!("`{name}`: a PLY with no end to its header"))?;
        let head = String::from_utf8_lossy(&bytes[..head_end + 10]).to_string();
        let count = |el: &str| {
            head.lines()
                .find_map(|l| {
                    l.strip_prefix(&format!("element {el} "))
                        .and_then(|n| n.trim().parse::<u64>().ok())
                })
                .unwrap_or(0)
        };
        let (verts, faces) = (count("vertex"), count("face"));
        let ascii = head.contains("format ascii");
        let mut b = Bounds::default();
        if ascii {
            let body = String::from_utf8_lossy(&bytes[head_end + 10..]).to_string();
            for l in body
                .lines()
                .filter(|l| !l.trim().is_empty())
                .take(verts as usize)
            {
                if let Some(p) = three(&mut l.split_whitespace()) {
                    b.add(p);
                }
            }
        }
        let about = format!(
            "3D model `{name}` (PLY, {}): {verts} vertices, {faces} faces{}.",
            if ascii { "text" } else { "binary" },
            b.said()
        );
        let form = if ascii {
            text.map(String::from)
        } else {
            Some(head)
        };
        return Ok((about, form));
    }
    if end == "stl" {
        let ascii = bytes.starts_with(b"solid") && text.is_some_and(|t| t.contains("facet"));
        let mut b = Bounds::default();
        let faces = if ascii {
            let t = text.unwrap_or("");
            for l in t.lines() {
                let mut w = l.split_whitespace();
                if w.next() == Some("vertex") {
                    if let Some(p) = three(&mut w) {
                        b.add(p);
                    }
                }
            }
            t.lines()
                .filter(|l| l.trim_start().starts_with("facet"))
                .count() as u64
        } else {
            let n = bytes
                .get(80..84)
                .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as u64)
                .ok_or_else(|| format!("`{name}`: an STL cut short"))?;
            for i in 0..n as usize {
                let at = 84 + i * 50 + 12;
                for v in 0..3 {
                    let f = |k: usize| {
                        bytes
                            .get(at + v * 12 + k * 4..at + v * 12 + k * 4 + 4)
                            .map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]) as f64)
                    };
                    if let (Some(x), Some(y), Some(z)) = (f(0), f(1), f(2)) {
                        b.add([x, y, z]);
                    }
                }
            }
            n
        };
        let about = format!(
            "3D model `{name}` (STL, {}): {faces} triangles{}.",
            if ascii { "text" } else { "binary" },
            b.said()
        );
        return Ok((about, if ascii { text.map(String::from) } else { None }));
    }
    if end == "obj" {
        let t = text.ok_or_else(|| format!("`{name}`: an OBJ that is not text"))?;
        let mut b = Bounds::default();
        let (mut faces, mut normals, mut uvs) = (0u64, 0u64, 0u64);
        let mut objects = vec![];
        let mut materials = vec![];
        for l in t.lines() {
            let mut w = l.split_whitespace();
            match w.next() {
                Some("v") => {
                    if let Some(p) = three(&mut w) {
                        b.add(p);
                    }
                }
                Some("vn") => normals += 1,
                Some("vt") => uvs += 1,
                Some("f") => faces += 1,
                Some("o") | Some("g") => objects.extend(w.next().map(String::from)),
                Some("usemtl") => materials.extend(w.next().map(String::from)),
                _ => {}
            }
        }
        materials.dedup();
        let about = format!(
            "3D model `{name}` (OBJ): {} vertices, {faces} faces, {normals} normals, {uvs} texture coordinates{}{}{}.",
            b.n,
            if objects.is_empty() { String::new() } else { format!("; objects {}", objects.join(", ")) },
            if materials.is_empty() { String::new() } else { format!("; materials {}", materials.join(", ")) },
            b.said()
        );
        return Ok((about, Some(t.to_string())));
    }
    if bytes.starts_with(b"PK\x03\x04") {
        // USDZ: a package of files, read by name only.
        let z = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .map_err(|e| format!("`{name}`: {e}"))?;
        let inside: Vec<String> = z
            .file_names()
            .filter_map(|n| n.ok())
            .map(|n| n.to_string())
            .collect();
        return Ok((
            format!(
                "3D model `{name}` (USDZ package of {} files: {}). Its scene is binary USD, which is not read here.",
                inside.len(),
                inside.join(", ")
            ),
            None,
        ));
    }
    if let Some(t) = text.filter(|t| t.starts_with("#usda")) {
        let prims = t
            .lines()
            .filter(|l| l.trim_start().starts_with("def "))
            .count();
        return Ok((
            format!("3D model `{name}` (USDA, text): {prims} prims defined."),
            Some(t.to_string()),
        ));
    }
    if bytes.starts_with(b"PXR-USDC") {
        return Ok((
            format!(
                "3D model `{name}` (binary USD, {}). Its scene is binary, which is not read here.",
                size_text(bytes.len() as u64)
            ),
            None,
        ));
    }
    Err(format!(
        "`{name}` is not a 3D model this engine reads (glTF, GLB, OBJ, STL, PLY, USDZ, USDA)"
    ))
}

fn gltf_about(name: &str, kind: &str, v: &Value) -> String {
    let n = |k: &str| v[k].as_array().map_or(0, |a| a.len());
    let mut b = Bounds::default();
    let (mut verts, mut tris) = (0u64, 0u64);
    for mesh in v["meshes"].as_array().into_iter().flatten() {
        for prim in mesh["primitives"].as_array().into_iter().flatten() {
            if let Some(i) = prim["attributes"]["POSITION"].as_u64() {
                let acc = &v["accessors"][i as usize];
                verts += acc["count"].as_u64().unwrap_or(0);
                let p = |k: &str| -> Option<[f64; 3]> {
                    let a = acc[k].as_array()?;
                    Some([
                        a.first()?.as_f64()?,
                        a.get(1)?.as_f64()?,
                        a.get(2)?.as_f64()?,
                    ])
                };
                if let (Some(lo), Some(hi)) = (p("min"), p("max")) {
                    b.add(lo);
                    b.add(hi);
                }
            }
            let mode = prim["mode"].as_u64().unwrap_or(4);
            let count = match prim["indices"].as_u64() {
                Some(i) => v["accessors"][i as usize]["count"].as_u64().unwrap_or(0),
                None => prim["attributes"]["POSITION"]
                    .as_u64()
                    .and_then(|i| v["accessors"][i as usize]["count"].as_u64())
                    .unwrap_or(0),
            };
            if mode == 4 {
                tris += count / 3;
            }
        }
    }
    format!(
        "3D model `{name}` ({kind} {}): {} scenes, {} nodes, {} meshes, {} materials, {} textures, {} animations; {verts} vertices, {tris} triangles{}.",
        v["asset"]["version"].as_str().unwrap_or("?"),
        n("scenes"),
        n("nodes"),
        n("meshes"),
        n("materials"),
        n("textures"),
        n("animations"),
        b.said()
    )
}

/// glTF's JSON, with the data written inside it in base64 left out.
fn gltf_form(v: &Value) -> String {
    let mut v = v.clone();
    for k in ["buffers", "images"] {
        for b in v[k].as_array_mut().into_iter().flatten() {
            if let Some(uri) = b["uri"].as_str() {
                if uri.starts_with("data:") {
                    b["uri"] = json!(format!(
                        "(data written in the file: {} characters)",
                        uri.len()
                    ));
                }
            }
        }
    }
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

// ------------------------------------------------------------ a tool's answer

/// The files a tool answered, by their paths: a text that is the path of
/// a file of a kind a model is shown (not a text file: a tool that names
/// one has not shown it), alone or in a list or a record.
pub fn paths_in(v: &Value) -> Vec<String> {
    fn walk(v: &Value, depth: usize, out: &mut Vec<String>) {
        if depth > 3 || out.len() >= 16 {
            return;
        }
        match v {
            Value::String(s) => {
                let end = ending(s);
                let known = crate::media::IMAGE.contains(&end.as_str())
                    || crate::media::AUDIO.contains(&end.as_str())
                    || VIDEO.contains(&end.as_str())
                    || MODEL3D.contains(&end.as_str())
                    || matches!(
                        end.as_str(),
                        "pdf" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp"
                    );
                if known && a_path(s) && !s.contains('\n') && !out.contains(s) {
                    out.push(s.clone());
                }
            }
            Value::Array(items) => items.iter().for_each(|i| walk(i, depth + 1, out)),
            Value::Object(m) => m.values().for_each(|i| walk(i, depth + 1, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    walk(v, 0, &mut out);
    out
}

/// What an MCP tool answered besides text: each picture, recording or
/// embedded file kept under `out/files/`, and its path. `text` is what it
/// said in words.
pub fn mcp_parts(content: &Value, root: Option<&Path>, label: &str) -> Result<Vec<String>, String> {
    let mut paths = vec![];
    for c in content.as_array().into_iter().flatten() {
        let (data, mime) = match c["type"].as_str() {
            Some("image") | Some("audio") => (c["data"].as_str(), c["mimeType"].as_str()),
            Some("resource") => (
                c["resource"]["blob"].as_str(),
                c["resource"]["mimeType"].as_str(),
            ),
            _ => continue,
        };
        let Some(data) = data else { continue };
        let bytes = crate::media::decode64(data)
            .map_err(|e| format!("{label}: a file in the answer is {e}"))?;
        paths.push(
            keep(root, label, &bytes, mime.unwrap_or("")).map_err(|e| format!("{label}: {e}"))?,
        );
    }
    Ok(paths)
}

/// Whether a response's media type is a file, not words.
pub fn is_file_type(ctype: &str) -> bool {
    let t = ctype
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    t.starts_with("image/")
        || t.starts_with("audio/")
        || t.starts_with("video/")
        || t.starts_with("model/")
        || matches!(
            t.as_str(),
            "application/pdf"
                | "application/octet-stream"
                | "application/zip"
                | "application/gzip"
                | "application/x-gzip"
                | "application/x-tar"
                | "application/zstd"
                | "application/x-bzip2"
                | "application/x-xz"
                | "application/x-7z-compressed"
        )
        || t.starts_with("application/vnd.openxmlformats")
        || t.starts_with("application/vnd.oasis")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_read_as_people_write_them() {
        assert_eq!(bytes_said("20 MB"), Some(20 * 1024 * 1024));
        assert_eq!(bytes_said("512KB"), Some(512 * 1024));
        assert_eq!(bytes_said("900"), Some(900));
        assert_eq!(bytes_said("2 TB"), None);
        assert_eq!(bytes_said("0 MB"), None);
    }

    #[test]
    fn a_file_is_known_by_its_first_bytes_then_its_name() {
        assert_eq!(what("a.bin", b"%PDF-1.4 ...").0, Kind::Pdf);
        assert_eq!(what("a.mp4", b"\0\0\0\x18ftypisom").1, "video/mp4");
        assert_eq!(what("a.m4a", b"\0\0\0\x18ftypM4A ").0, Kind::Audio);
        assert_eq!(what("a.glb", b"glTF\x02\0\0\0").0, Kind::Model3D);
        assert_eq!(what("a.obj", b"v 0 0 0\n").0, Kind::Model3D);
        assert_eq!(what("a.md", b"# hi").1, "text/markdown");
        assert_eq!(what("a.dat", &[0, 1, 2, 255]).0, Kind::Other);
    }

    #[test]
    fn a_model_is_described_by_its_numbers() {
        let obj = "o cube\nv 0 0 0\nv 1 0 0\nv 1 2 0\nv 0 0 3\nf 1 2 3\nf 1 3 4\n";
        let (about, form) = model_text("cube.obj", obj.as_bytes()).unwrap();
        assert!(about.contains("4 vertices, 2 faces"), "{about}");
        assert!(about.contains("x 0..1, y 0..2, z 0..3"), "{about}");
        assert!(form.unwrap().contains("f 1 3 4"));
        // A binary STL of one triangle.
        let mut stl = vec![0u8; 80];
        stl.extend(1u32.to_le_bytes());
        stl.extend([0u8; 12]);
        for p in [[0f32, 0., 0.], [2., 0., 0.], [0., 1., 0.]] {
            for x in p {
                stl.extend(x.to_le_bytes());
            }
        }
        stl.extend([0u8; 2]);
        let (about, form) = model_text("t.stl", &stl).unwrap();
        assert!(
            about.contains("binary): 1 triangles; bounds x 0..2, y 0..1"),
            "{about}"
        );
        assert!(form.is_none());
    }
}
