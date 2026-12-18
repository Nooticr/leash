//! The models a program can name without looking anything up:
//! `hub::text::qwen_0_5b`, `hub::speech_to_text::whisper_tiny`.
//!
//! A name of the catalogue stands for a repository of the Hugging Face hub
//! and the file to take from it, and says what the model does. Any other
//! model of the hub is written out, under what it does:
//! `hub::text("owner/name", "q4_k_m")`.
//!
//! What a model does decides how it is served on this machine and what a
//! task performed by it takes and gives.

/// What a model does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Reads a conversation, answers in words: what an agent has always been.
    Text,
    /// Hears a recording, writes down what is said.
    SpeechToText,
    /// Reads a text aloud, into a recording.
    TextToSpeech,
    /// Draws what a text describes.
    TextToImage,
    /// Turns a text into numbers that stand for what it means: what
    /// `index: meaning` and `recall` compare. It performs no task.
    Embedding,
}

pub const KINDS: [Kind; 5] = [
    Kind::Text,
    Kind::SpeechToText,
    Kind::TextToSpeech,
    Kind::TextToImage,
    Kind::Embedding,
];

impl Kind {
    /// The word it is written with, after `hub::` and after `does:`.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::SpeechToText => "speech_to_text",
            Kind::TextToSpeech => "text_to_speech",
            Kind::TextToImage => "text_to_image",
            Kind::Embedding => "embedding",
        }
    }

    pub fn of(word: &str) -> Option<Kind> {
        KINDS.into_iter().find(|k| k.word() == word)
    }

    /// In a sentence: "a model that ...".
    pub fn says(self) -> &'static str {
        match self {
            Kind::Text => "answers in words",
            Kind::SpeechToText => "writes down what a recording says",
            Kind::TextToSpeech => "reads a text aloud",
            Kind::TextToImage => "draws what a text describes",
            Kind::Embedding => "turns a text into numbers that stand for what it means",
        }
    }

    /// How a model of this kind is served on this machine when neither the
    /// agent nor the catalogue says: a command that answers the OpenAI
    /// protocol on `{port}`. `{with}` is the model's second file, for a
    /// model that has one.
    pub fn serve(self, two_files: bool) -> &'static str {
        match (self, two_files) {
            (Kind::Text, false) => crate::serve_local::DEFAULT,
            (Kind::Text, true) => "llama-server -m {model} -mm {with} --port {port} --ctx-size 8192",
            (Kind::SpeechToText, _) => {
                "whisper-server -m {model} --port {port} --inference-path /v1/audio/transcriptions --language auto"
            }
            (Kind::TextToSpeech, false) => "llama-server -m {model} --port {port}",
            (Kind::TextToSpeech, true) => "llama-server -m {model} -mm {with} --port {port}",
            (Kind::TextToImage, _) => "sd-server -m {model} --listen-port {port}",
            (Kind::Embedding, false) => {
                "llama-server -m {model} --port {port} --embeddings --pooling mean"
            }
            (Kind::Embedding, true) => {
                "llama-server -m {model} -mm {with} --port {port} --embeddings --pooling mean"
            }
        }
    }

    /// The program a model of this kind is served by, and where it comes
    /// from: for whoever does not have it yet.
    pub fn server(self) -> (&'static str, &'static str) {
        match self {
            Kind::Text | Kind::TextToSpeech | Kind::Embedding => ("llama-server", "llama.cpp"),
            Kind::SpeechToText => ("whisper-server", "whisper.cpp"),
            Kind::TextToImage => ("sd-server", "stable-diffusion.cpp"),
        }
    }
}

/// One model of the catalogue.
#[derive(Debug, Clone, Copy)]
pub struct Model {
    pub kind: Kind,
    /// The last part of its path: `qwen_0_5b`.
    pub name: &'static str,
    /// `owner/name` on the hub.
    pub repo: &'static str,
    /// The file to take: a part of its name, or a pattern with `*`.
    pub file: &'static str,
    /// A second file the model needs beside the first (`{with}`).
    pub with: Option<&'static str>,
    /// What is downloaded, in megabytes.
    pub size: u32,
    pub about: &'static str,
    /// How it is served, when its kind's way is not enough.
    pub serve: Option<&'static str>,
}

impl Model {
    /// `hub::text::qwen_0_5b`.
    pub fn path(&self) -> String {
        format!("hub::{}::{}", self.kind.word(), self.name)
    }
}

const fn text(
    name: &'static str,
    repo: &'static str,
    file: &'static str,
    size: u32,
    about: &'static str,
) -> Model {
    Model {
        kind: Kind::Text,
        name,
        repo,
        file,
        with: None,
        size,
        about,
        serve: None,
    }
}

const fn hears(name: &'static str, file: &'static str, size: u32, about: &'static str) -> Model {
    Model {
        kind: Kind::SpeechToText,
        name,
        repo: "ggerganov/whisper.cpp",
        file,
        with: None,
        size,
        about,
        serve: None,
    }
}

const fn speaks(
    name: &'static str,
    repo: &'static str,
    file: &'static str,
    with: &'static str,
    size: u32,
    about: &'static str,
) -> Model {
    Model {
        kind: Kind::TextToSpeech,
        name,
        repo,
        file,
        with: Some(with),
        size,
        about,
        serve: None,
    }
}

const fn draws(
    name: &'static str,
    repo: &'static str,
    file: &'static str,
    size: u32,
    about: &'static str,
    serve: Option<&'static str>,
) -> Model {
    Model {
        kind: Kind::TextToImage,
        name,
        repo,
        file,
        with: None,
        size,
        about,
        serve,
    }
}

/// One step, no guidance: how the distilled models are meant to be asked.
const ONE_STEP: &str = "sd-server -m {model} --listen-port {port} --steps 1 --cfg-scale 1.0";

/// The catalogue. Every repository and file was read on the hub when the
/// entry was written; `tests/models.rs` holds each pattern to one file of
/// the listing it was read from.
pub const MODELS: [Model; 31] = [
    text(
        "qwen_0_5b",
        "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
        "q4_k_m",
        491,
        "Qwen2.5, 0.5B: the smallest that follows an instruction; one choice a task",
    ),
    text(
        "qwen_1_5b",
        "Qwen/Qwen2.5-1.5B-Instruct-GGUF",
        "q4_k_m",
        1117,
        "Qwen2.5, 1.5B: short structured results on a laptop",
    ),
    text(
        "qwen_3b",
        "Qwen/Qwen2.5-3B-Instruct-GGUF",
        "q4_k_m",
        2105,
        "Qwen2.5, 3B: tools and longer results",
    ),
    text(
        "qwen3_0_6b",
        "Qwen/Qwen3-0.6B-GGUF",
        "Q8_0",
        639,
        "Qwen3, 0.6B: small, and can think before it answers",
    ),
    text(
        "qwen3_1_7b",
        "Qwen/Qwen3-1.7B-GGUF",
        "Q8_0",
        1834,
        "Qwen3, 1.7B",
    ),
    text(
        "qwen3_4b",
        "Qwen/Qwen3-4B-GGUF",
        "Q4_K_M",
        2497,
        "Qwen3, 4B: the most able of this list on a machine without a graphics card",
    ),
    text(
        "smollm_360m",
        "HuggingFaceTB/SmolLM2-360M-Instruct-GGUF",
        "q8_0",
        386,
        "SmolLM2, 360M: to try a workflow end to end in seconds",
    ),
    text(
        "smollm_1_7b",
        "HuggingFaceTB/SmolLM2-1.7B-Instruct-GGUF",
        "q4_k_m",
        1056,
        "SmolLM2, 1.7B",
    ),
    text(
        "gemma_1b",
        "ggml-org/gemma-3-1b-it-GGUF",
        "Q4_K_M",
        806,
        "Gemma 3, 1B",
    ),
    text(
        "gemma_4b",
        "ggml-org/gemma-3-4b-it-GGUF",
        "gemma-3-4b-it-Q4_K_M",
        2490,
        "Gemma 3, 4B",
    ),
    text(
        "gemma4_e2b",
        "unsloth/gemma-4-E2B-it-GGUF",
        "gemma-4-E2B-it-Q4_K_M",
        3107,
        "Gemma 4 E2B: 2.3B at work of 5.1B; a system role, thinks when let",
    ),
    text(
        "gemma4_e4b",
        "unsloth/gemma-4-E4B-it-GGUF",
        "gemma-4-E4B-it-Q4_K_M",
        4977,
        "Gemma 4 E4B: 4.5B at work of 8B; a system role, thinks when let",
    ),
    text(
        "gemma4_12b",
        "unsloth/gemma-4-12b-it-GGUF",
        "gemma-4-12b-it-Q4_K_M",
        7122,
        "Gemma 4, 12B: the most able Gemma here; slow on a processor alone",
    ),
    text(
        "llama_1b",
        "bartowski/Llama-3.2-1B-Instruct-GGUF",
        "Q4_K_M",
        808,
        "Llama 3.2, 1B",
    ),
    text(
        "llama_3b",
        "bartowski/Llama-3.2-3B-Instruct-GGUF",
        "Q4_K_M",
        2019,
        "Llama 3.2, 3B",
    ),
    text(
        "phi_mini",
        "microsoft/Phi-3-mini-4k-instruct-gguf",
        "q4",
        2393,
        "Phi-3 mini, 3.8B",
    ),
    text(
        "phi4_mini",
        "unsloth/Phi-4-mini-instruct-GGUF",
        "Phi-4-mini-instruct-Q4_K_M",
        2492,
        "Phi-4 mini, 3.8B: Microsoft's small one; no thinking",
    ),
    text(
        "phi4",
        "microsoft/phi-4-gguf",
        "phi-4-Q4_K.gguf",
        9053,
        "Phi-4, 14B: Microsoft's; slow on a processor alone",
    ),
    hears(
        "whisper_tiny",
        "ggml-tiny.bin",
        78,
        "Whisper tiny: any language, fast, rough on names",
    ),
    hears(
        "whisper_tiny_en",
        "ggml-tiny.en.bin",
        78,
        "Whisper tiny, English only",
    ),
    hears(
        "whisper_base",
        "ggml-base.bin",
        148,
        "Whisper base: any language, a fair first choice",
    ),
    hears(
        "whisper_base_en",
        "ggml-base.en.bin",
        148,
        "Whisper base, English only",
    ),
    hears(
        "whisper_small",
        "ggml-small.bin",
        488,
        "Whisper small: any language, noticeably more exact",
    ),
    hears(
        "whisper_small_en",
        "ggml-small.en.bin",
        488,
        "Whisper small, English only",
    ),
    speaks(
        "tiny_voca",
        "ggml-org/tiny-voca-GGUF",
        "tiny-voca*",
        "mmproj-*",
        26,
        "tiny-voca, 4.5M: English, two voices; the smallest voice there is",
    ),
    speaks(
        "kokoro",
        "ggml-org/Kokoro-82M-GGUF",
        "Kokoro-82M-F32*",
        "mmproj-*",
        270,
        "Kokoro, 82M: English read from text, many voices",
    ),
    speaks(
        "soprano",
        "ggml-org/Soprano-1.1-80M-GGUF",
        "Soprano-1.1-80M-Q8_0*",
        "mmproj-*",
        146,
        "Soprano, 80M: English, one voice",
    ),
    draws(
        "sdxs",
        "concedo/sdxs-512-tinySDdistilled-GGUF",
        "sdxs-512-tinySDdistilled_Q8_0",
        683,
        "SDXS 512: one step a picture; the quickest on a machine without a graphics card",
        Some(ONE_STEP),
    ),
    draws(
        "sd_turbo",
        "Green-Sky/SD-Turbo-GGUF",
        "sd_turbo-f16-q8_0",
        2024,
        "SD Turbo: one step a picture, 512 by 512",
        Some(ONE_STEP),
    ),
    draws(
        "sd_1_5",
        "second-state/stable-diffusion-v1-5-GGUF",
        "Q4_0",
        1567,
        "Stable Diffusion 1.5: twenty steps a picture, slow without a graphics card",
        None,
    ),
    Model {
        kind: Kind::Embedding,
        name: "nomic_embed_v1_5",
        repo: "nomic-ai/nomic-embed-text-v1.5-GGUF",
        file: "Q4_K_M",
        with: None,
        size: 84,
        about: "Nomic Embed v1.5: a passage or a question as 768 numbers, for `index: meaning`",
        serve: None,
    },
];

/// The names of a kind, for a refusal that lists what there is.
fn names(kind: Kind) -> String {
    MODELS
        .iter()
        .filter(|m| m.kind == kind)
        .map(|m| m.name)
        .collect::<Vec<_>>()
        .join(", ")
}

fn kinds() -> String {
    KINDS
        .iter()
        .map(|k| format!("`hub::{}`", k.word()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What is written after `hub::`: the kind, and the name when there is one
/// (`hub::text::qwen_0_5b`; `hub::text`, before `("owner/name", "file")`).
pub fn kind_of(path: &str) -> Result<(Kind, Option<&str>), String> {
    if path == "hub" {
        return Err(format!(
            "`hub` says what the model does next: {}; `hub::text::qwen_0_5b` is one of the catalogue, `hub::text(\"owner/name\", \"file\")` any other",
            kinds()
        ));
    }
    let rest = path.strip_prefix("hub::").unwrap_or(path);
    let (word, name) = match rest.split_once("::") {
        Some((w, n)) => (w, Some(n)),
        None => (rest, None),
    };
    let kind = Kind::of(word)
        .ok_or_else(|| format!("`hub::{word}` is not a kind of model: there is {}", kinds()))?;
    Ok((kind, name))
}

/// The model a path of the catalogue names.
pub fn find(path: &str) -> Result<&'static Model, String> {
    let (kind, name) = kind_of(path)?;
    let Some(name) = name else {
        return Err(format!(
            "`{path}` is a kind of model, not a model: name one (`{path}::{}`) or write one of the hub out (`{path}(\"owner/name\", \"file\")`)",
            MODELS.iter().find(|m| m.kind == kind).map_or("...", |m| m.name)
        ));
    };
    MODELS
        .iter()
        .find(|m| m.kind == kind && m.name == name)
        .ok_or_else(|| {
            let elsewhere = MODELS.iter().find(|m| m.name == name);
            match elsewhere {
                Some(m) => format!(
                    "`{name}` {}: it is `{}`",
                    m.kind.says(),
                    m.path()
                ),
                None => format!(
                    "the catalogue has no `{path}`. `hub::{}` has: {}. Any other model of the hub is written out: `hub::{}(\"owner/name\", \"file\")`",
                    kind.word(),
                    names(kind),
                    kind.word()
                ),
            }
        })
}

/// The catalogue as `leash models` prints it.
pub fn listing() -> String {
    let mut out = String::new();
    for kind in KINDS {
        let (server, from) = kind.server();
        out.push_str(&format!(
            "hub::{}  a model that {}; served by `{server}` ({from})\n",
            kind.word(),
            kind.says()
        ));
        let wide = MODELS
            .iter()
            .filter(|m| m.kind == kind)
            .map(|m| m.name.len())
            .max()
            .unwrap_or(0);
        for m in MODELS.iter().filter(|m| m.kind == kind) {
            let size = if m.size >= 1000 {
                format!("{:.1} GB", m.size as f64 / 1000.0)
            } else {
                format!("{} MB", m.size)
            };
            out.push_str(&format!(
                "  {:wide$}  {size:>7}  {}\n  {:wide$}           {}\n",
                m.name, m.about, "", m.repo
            ));
        }
        out.push('\n');
    }
    out.push_str(
        "Any other model of the hub: hub::text(\"owner/name\", \"file\"), and so for each kind.\n",
    );
    out
}
