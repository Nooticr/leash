//! Models by name: the catalogue (`hub::text::qwen_0_5b`), any model of
//! the hub written out (`hub::text("owner/name", "q4_k_m")`), and the
//! models that hear, speak and draw.

use leash::catalogue::{self, Kind, MODELS};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::PathBuf;

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-models-test-{}", std::process::id()));
    let p = dir.join(name);
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::remove_file(&p);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    p
}

// ------------------------------------------------------------ the catalogue

/// The files of each repository of the catalogue, as the hub listed them
/// the day the catalogue was written: `repository <tab> file <tab> bytes`.
fn listing() -> Vec<(String, String, u64)> {
    std::fs::read_to_string("tests/hub_listing.tsv")
        .unwrap()
        .lines()
        .map(|l| {
            let mut parts = l.split('\t');
            (
                parts.next().unwrap().to_string(),
                parts.next().unwrap().to_string(),
                parts.next().unwrap().parse().unwrap(),
            )
        })
        .collect()
}

/// The one file a pattern names, chosen as the hub module chooses it.
fn one_file<'a>(
    files: &'a [(String, String, u64)],
    repo: &str,
    pattern: &str,
) -> Result<&'a (String, String, u64), String> {
    let mut found: Vec<_> = files
        .iter()
        .filter(|(r, f, _)| r == repo && leash::hub::matches(pattern, f))
        .collect();
    if found.len() > 1 && found.iter().any(|(_, f, _)| f.ends_with(".gguf")) {
        found.retain(|(_, f, _)| f.ends_with(".gguf"));
    }
    match found.as_slice() {
        [one] => Ok(one),
        many => Err(format!(
            "`{pattern}` names {} files of {repo}: {:?}",
            many.len(),
            many.iter().map(|(_, f, _)| f).collect::<Vec<_>>()
        )),
    }
}

#[test]
fn every_model_of_the_catalogue_names_one_file_of_its_repository() {
    let files = listing();
    for m in &MODELS {
        let main = one_file(&files, m.repo, m.file).unwrap_or_else(|e| panic!("{}: {e}", m.path()));
        let mut bytes = main.2;
        if let Some(with) = m.with {
            let second =
                one_file(&files, m.repo, with).unwrap_or_else(|e| panic!("{}: {e}", m.path()));
            assert_ne!(second.1, main.1, "{}", m.path());
            bytes += second.2;
        }
        // The size it is listed with is the size of what is fetched.
        let mb = bytes as f64 / 1e6;
        assert!(
            (mb - m.size as f64).abs() <= (m.size as f64 * 0.03).max(2.0),
            "{} says {} MB, and its files are {mb:.0} MB",
            m.path(),
            m.size
        );
    }
}

#[test]
fn the_catalogue_is_a_list_a_person_can_write_from() {
    // Every kind has something to begin with, and no name is said twice.
    for kind in catalogue::KINDS {
        assert!(MODELS.iter().any(|m| m.kind == kind), "{}", kind.word());
    }
    for (i, m) in MODELS.iter().enumerate() {
        assert!(
            m.name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
            "{}",
            m.name
        );
        assert!(
            !MODELS[..i].iter().any(|o| o.name == m.name),
            "{} is there twice",
            m.name
        );
        assert_eq!(catalogue::find(&m.path()).unwrap().repo, m.repo);
        // A model with a second file is served with it.
        let served = m.serve.unwrap_or(m.kind.serve(m.with.is_some()));
        assert_eq!(served.contains("{with}"), m.with.is_some(), "{}", m.path());
        assert!(served.contains("{model}") && served.contains("{port}"));
    }
    let shown = catalogue::listing();
    for m in &MODELS {
        assert!(shown.contains(m.name) && shown.contains(m.repo));
    }
    assert!(shown.contains("hub::text(\"owner/name\", \"file\")"));
}

const DESK: &str = r#"
use roles { owner }
workflow main(name: Text) -> Text {
  agent: here
  on fail { retry 1 then notify owner "x" then abort }
  task greet -> note: Text { goal: "Greet {name}" ensure note.exists }
  ensure note.exists
  return note
}
"#;

#[test]
fn a_model_is_named_from_the_catalogue_or_written_out() {
    // In an agent.
    let p = accepted(&format!(
        "agent here {{ provider: local model: hub::text::qwen_0_5b }}\n{DESK}"
    ));
    let a = p.file.agent("here").unwrap();
    assert_eq!(
        a.source,
        Some(("Qwen/Qwen2.5-0.5B-Instruct-GGUF".into(), "q4_k_m".into()))
    );
    assert_eq!(a.does, None);
    // Written out: any repository, by the part of a file's name.
    let p = accepted(&format!(
        "agent here {{ provider: local model: hub::text(\"someone/tiny-GGUF\", \"q8_0\") }}\n{DESK}"
    ));
    assert_eq!(
        p.file.agent("here").unwrap().source,
        Some(("someone/tiny-GGUF".into(), "q8_0".into()))
    );
    // A text model's file is its `.gguf` when nothing says which.
    let p = accepted(&format!(
        "agent here {{ provider: local model: hub::text(\"someone/tiny-GGUF\") }}\n{DESK}"
    ));
    assert_eq!(
        p.file.agent("here").unwrap().source.as_ref().unwrap().1,
        "gguf"
    );
    // Named at the top of a file, for several agents.
    let p = accepted(&format!(
        "let small = await hub::text::smollm_360m\nagent here {{ provider: local model: small }}\nagent there {{ provider: local model: small }}\n{DESK}"
    ));
    for name in ["here", "there"] {
        assert_eq!(
            p.file.agent(name).unwrap().source.as_ref().unwrap().0,
            "HuggingFaceTB/SmolLM2-360M-Instruct-GGUF"
        );
    }
    // What was written before the catalogue is still read.
    for old in [
        "agent here { provider: local model: huggingface(\"someone/tiny-GGUF\", \"q8_0\") }",
        "let m = await huggingface::download(\"someone/tiny-GGUF\", \"q8_0\")\nagent here { provider: local model: m }",
    ] {
        let p = accepted(&format!("{old}\n{DESK}"));
        assert_eq!(
            p.file.agent("here").unwrap().source,
            Some(("someone/tiny-GGUF".into(), "q8_0".into()))
        );
    }
    // A model that does something else says so by where it is.
    let p = accepted(&format!(
        "agent here {{ provider: local model: hub::text::qwen_0_5b }}\nagent ear {{ provider: local model: hub::speech_to_text::whisper_base }}\nlet kokoro = await hub::text_to_speech::kokoro\nagent voice {{ provider: local model: kokoro }}\n{DESK}"
    ));
    assert_eq!(p.file.agent("ear").unwrap().does, Some(Kind::SpeechToText));
    let voice = p.file.agent("voice").unwrap();
    assert_eq!(voice.does, Some(Kind::TextToSpeech));
    assert_eq!(voice.with.as_deref(), Some("mmproj-*"));
    assert!(leash::serve_local::command(voice).contains("-mm {with}"));
    assert!(leash::serve_local::command(p.file.agent("ear").unwrap()).starts_with("whisper-server"));
    assert!(leash::serve_local::command(p.file.agent("here").unwrap()).starts_with("llama-server"));
    // The agent's own `serve` is the last word.
    let p = accepted(&format!(
        "agent here {{ provider: local model: hub::text::qwen_0_5b serve: \"mine {{model}} {{port}}\" }}\n{DESK}"
    ));
    assert_eq!(
        leash::serve_local::command(p.file.agent("here").unwrap()),
        "mine {model} {port}"
    );
}

#[test]
fn a_model_fetched_inside_a_workflow_is_named_the_same_way() {
    let p = accepted(
        r#"
use roles { owner }
workflow main() -> Text {
  on fail { retry 0 then notify owner "x" then abort }
  let file = await hub::speech_to_text::whisper_tiny
  ensure file.exists
  return file
}
test "it is the hub that is asked" {
  run main() as owner
  tool download returns "/models/ggml-tiny.bin"
  expect done
  expect result == "/models/ggml-tiny.bin"
}"#,
    );
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}", r.failures.join("\n"));
    }
}

#[test]
fn a_name_the_catalogue_does_not_have_is_refused_with_what_it_has() {
    let with = |model: &str| format!("agent here {{ provider: local model: {model} }}\n{DESK}");
    // Close, and wrong: the names of that kind are listed.
    refused(&with("hub::text::qwen"), "`hub::text` has: qwen_0_5b");
    refused(
        &with("hub::text::qwen"),
        "hub::text(\"owner/name\", \"file\")",
    );
    // Under the wrong kind: where it is.
    refused(
        &with("hub::text::whisper_tiny"),
        "it is `hub::speech_to_text::whisper_tiny`",
    );
    refused(&with("hub::speech::whisper_tiny"), "is not a kind of model");
    refused(&with("hub::text"), "is a kind of model, not a model");
    refused(&with("hub::text::qwen_0_5b(\"x\")"), "written alone");
    refused(&with("hub(\"a/b\")"), "says what the model does next");
    // Only a text model's file can go unsaid.
    refused(
        &with("hub::speech_to_text(\"ggerganov/whisper.cpp\")"),
        "say which file",
    );
    refused("let x = 3", "at the top of a file, `let` names a model");
    refused(
        &format!("agent here {{ provider: local }}\n{DESK}"),
        "`leash models` lists them",
    );
}

// --------------------------------------------- hearing, speaking, drawing

const STUDIO: &str = r#"
use roles { owner }
agent ear    { provider: local model: hub::speech_to_text::whisper_tiny }
agent writer { provider: local model: hub::text::qwen_0_5b }
agent voice  { provider: local model: hub::text_to_speech::tiny_voca }
agent brush  { provider: local model: hub::text_to_image::sdxs size: "512x512" }
workflow main(memo: Audio) -> Image {
  agent: writer
  on fail { retry 1 then notify owner "x" then abort }
  HEAR
  ANSWER
  SAY
  DRAW
  ensure cover.exists
  return cover
}"#;

fn studio(change: &[(&str, &str)]) -> String {
    let mut parts = [
        (
            "HEAR",
            "task hear -> said: Text { by: ear reads: [memo] ensure said.exists }",
        ),
        (
            "ANSWER",
            "task answer -> reply: Text { goal: \"Answer {said}\" ensure reply.exists }",
        ),
        (
            "SAY",
            "task say -> spoken: Audio { by: voice goal: \"{reply}\" ensure spoken.exists }",
        ),
        (
            "DRAW",
            "task draw -> cover: Image { by: brush goal: \"A card\" ensure cover.exists }",
        ),
    ];
    for (name, with) in change {
        parts.iter_mut().find(|(n, _)| n == name).unwrap().1 = with;
    }
    parts.iter().fold(STUDIO.to_string(), |src, (name, text)| {
        src.replace(name, text)
    })
}

#[test]
fn a_task_given_to_such_a_model_reads_and_hands_in_what_the_model_does() {
    accepted(&studio(&[]));
    // What each hands in.
    refused(
        &studio(&[(
            "SAY",
            "task say -> spoken: Text { by: voice goal: \"{reply}\" ensure spoken.exists }",
        )]),
        "it hands in a recording (`-> spoken: Audio`), not a Text",
    );
    refused(
        &studio(&[(
            "DRAW",
            "task draw -> cover: Audio { by: brush goal: \"A card\" ensure cover.exists }",
        )]),
        "it hands in a picture (`-> cover: Image`), not an Audio",
    );
    refused(
        &studio(&[(
            "HEAR",
            "task hear -> said: Int { by: ear reads: [memo] ensure said > 0 }",
        )]),
        "it hands in a text",
    );
    // One recording, by name.
    refused(
        &studio(&[(
            "HEAR",
            "task hear -> said: Text { by: ear goal: \"Write {memo} down\" ensure said.exists }",
        )]),
        "it is given one recording, an `Audio`, by `reads: [name]`; this task gives it none",
    );
    // No tool, and no judge of its own work.
    refused(
        &studio(&[("DRAW", "task draw -> cover: Image { by: brush goal: \"A card\" tools: [fetch] ensure cover.exists }")])
            .replace("use roles", "tools web { use: [fetch] }\nuse roles"),
        "it calls no tool",
    );
    refused(
        &studio(&[("DRAW", "task draw -> cover: Image { by: brush goal: \"A card\" ensure cover.exists ensure judge \"it is a card\" }")]),
        "it cannot judge its own result",
    );
    // The workflow's own agent counts as much as `by:`.
    refused(
        &studio(&[(
            "ANSWER",
            "task answer -> reply: Text { by: brush goal: \"Answer {said}\" ensure reply.exists }",
        )]),
        "it hands in a picture",
    );
    refused(
        &studio(&[]).replace("agent: writer", "agent: voice"),
        "task `answer` is given to `voice`, which reads a text aloud",
    );
    // A recording is not a picture, and neither is a number.
    refused(
        &studio(&[]).replace("return cover", "return spoken"),
        "Audio",
    );
}

#[test]
fn what_such_an_agent_may_say_of_itself_is_held_to_its_kind() {
    let with = |agent: &str| {
        format!("{agent}\n{DESK}").replace("agent: here", "agent: writer")
            + "\nagent writer { provider: local model: hub::text::qwen_0_5b }"
    };
    // A model that is not of the hub says what it does.
    let p = accepted(&with(
        "agent ear { provider: openai model: \"whisper-1\" does: speech_to_text language: \"fr\" }",
    ));
    assert_eq!(p.file.agent("ear").unwrap().does, Some(Kind::SpeechToText));
    accepted(&with(
        "agent ear { provider: local model: hub::speech_to_text::whisper_tiny does: speech_to_text }",
    ));
    refused(
        &with("agent ear { provider: local model: hub::speech_to_text::whisper_tiny does: text_to_image }"),
        "and `does` says `text_to_image`",
    );
    refused(
        &with("agent ear { provider: openai model: \"whisper-1\" does: listening }"),
        "`does` is `text`, `speech_to_text`, `text_to_speech`, `text_to_image`, `embedding`, not `listening`",
    );
    refused(
        &with("agent ear { provider: anthropic model: \"m\" does: speech_to_text }"),
        "`provider: local`",
    );
    refused(
        &with("agent ear { provider: openai model: \"whisper-1\" does: speech_to_text system: \"Listen well\" }"),
        "`system` would not be heard",
    );
    // Each kind's own setting.
    refused(
        &with("agent ear { provider: openai model: \"whisper-1\" does: speech_to_text voice: \"alloy\" }"),
        "`voice` is for a model that reads a text aloud",
    );
    refused(
        &with("agent brush { provider: openai model: \"gpt-image-1\" does: text_to_image size: \"large\" }"),
        "`size` is a width and a height",
    );
    refused(
        &with("agent plain { provider: openai model: \"gpt\" language: \"fr\" }"),
        "`language` is for a model that writes down what a recording says",
    );
}

#[test]
fn a_recording_and_a_picture_are_files_by_their_names() {
    use leash::media::{decode64, named_as, sniff, AUDIO, IMAGE};
    assert!(named_as("memo.wav", &AUDIO) && named_as("/a b/Memo.MP3", &AUDIO));
    assert!(!named_as("memo.png", &AUDIO) && !named_as("memo", &AUDIO));
    assert!(!named_as(".wav", &AUDIO) && !named_as("a/.wav", &AUDIO));
    assert!(!named_as("memo.wav\nand more", &AUDIO) && !named_as(" memo.wav", &AUDIO));
    assert!(named_as("card.png", &IMAGE) && !named_as("card.wav", &IMAGE));
    assert_eq!(sniff(b"RIFF\x24\0\0\0WAVEfmt "), Some(("wav", true)));
    assert_eq!(sniff(b"RIFF\x24\0\0\0WEBPVP8 "), Some(("webp", false)));
    assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some(("png", false)));
    assert_eq!(sniff(b"\xff\xd8\xff\xe0"), Some(("jpg", false)));
    assert_eq!(sniff(b"ID3\x04"), Some(("mp3", true)));
    assert_eq!(sniff(b"{\"error\": \"no\"}"), None);
    assert_eq!(sniff(b""), None);
    assert_eq!(decode64("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
    assert_eq!(decode64("aGVs\nbG8=").unwrap(), b"hello");
    assert!(decode64("a!b").is_err());

    // A value is held to its type where it comes in.
    let p = accepted(&studio(&[]));
    let r = Engine::live(&p)
        .journal(scratch("named.jsonl").to_str().unwrap())
        .run(None, &json!({"memo": "memo.txt"}), &json!({}), "owner");
    let why = match r {
        Err(e) => e,
        Ok(r) => format!("{:?}", r.outcome),
    };
    assert!(why.contains("memo"), "{why}");
}

// A stand-in for the servers of such models: it answers what an
// OpenAI-shaped server answers at each address, and writes down what it
// was sent.
const SERVER: &str = r#"
import base64, json, struct, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
port, log, mode = int(sys.argv[1]), sys.argv[2], sys.argv[3]
PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==")
def wav():
    data = b"\0\0" * 800
    return (b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt "
            + struct.pack("<IHHIIHH", 16, 1, 1, 16000, 32000, 2, 16) + b"data" + struct.pack("<I", len(data)) + data)
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, ctype, body, code=200):
        self.send_response(code); self.send_header("content-type", ctype)
        self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_GET(self):
        # whisper.cpp's server has no list of models: it is up all the same.
        if mode == "ear": self.send("text/plain", b"not found", 404)
        else: self.send("application/json", b'{"data": []}')
    def do_POST(self):
        body = self.rfile.read(int(self.headers["content-length"]))
        with open(log, "a") as f:
            f.write(json.dumps({"mode": mode, "path": self.path, "type": self.headers.get("content-type", ""),
                                "key": self.headers.get("authorization", ""), "body": body.decode("latin-1"),
                                "args": sys.argv[4:]}) + "\n")
        if self.path.endswith("/audio/transcriptions"):
            self.send("application/json", json.dumps({"text": " Can we move the meeting to Friday?\n"}).encode())
        elif self.path.endswith("/audio/speech"):
            self.send("audio/wav", wav())
        elif self.path.endswith("/images/generations"):
            picture = b"not a picture at all" if mode == "junk" else PNG
            self.send("application/json", json.dumps({"data": [{"b64_json": base64.b64encode(picture).decode()}]}).encode())
        else:
            self.send("application/json", json.dumps({"choices": [{"message": {"role": "assistant",
                "content": json.dumps({"reply": "Of course, Friday works well for me!"})}}],
                "usage": {"prompt_tokens": 3, "completion_tokens": 4}}).encode())
HTTPServer(("127.0.0.1", port), H).serve_forever()
"#;

/// What the stand-in servers were sent, in the order they were sent it.
fn sent(log: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn a_memo_is_heard_answered_read_aloud_and_drawn_by_four_servers() {
    let dir = scratch("studio");
    std::fs::create_dir_all(&dir).unwrap();
    let server = dir.join("serve.py");
    std::fs::write(&server, SERVER).unwrap();
    let log = dir.join("sent.jsonl");
    for model in ["ear.bin", "writer.gguf", "voice.gguf", "brush.gguf"] {
        std::fs::write(dir.join(model), "not a model").unwrap();
    }
    let memo = b"RIFF\x24\0\0\0WAVEfmt the memo itself".to_vec();
    std::fs::write(dir.join("memo.wav"), &memo).unwrap();
    let files = dir.join("made");
    std::env::set_var("LEASH_OUT", &files);
    let serve = |mode: &str| {
        format!(
            "python3 {} {{port}} {} {mode}",
            server.display().to_string().replace('\\', "/"),
            log.display().to_string().replace('\\', "/")
        )
    };
    let src = format!(
        r#"
use roles {{ owner }}
agent ear    {{ provider: local model: "ear.bin" does: speech_to_text language: "en" serve: "{} {{model}}" }}
agent writer {{ provider: local model: "writer.gguf" serve: "{}" max_turns: 2 }}
agent voice  {{ provider: local model: "voice.gguf" does: text_to_speech voice: "ana" serve: "{}" }}
agent brush  {{ provider: local model: "brush.gguf" does: text_to_image size: "256x256" serve: "{}" }}
type Card {{ said: Text, reply: Text, spoken: Audio, cover: Image }}
workflow main(memo: Audio) -> Card {{
  agent: writer
  on fail {{ retry 1 then notify owner "x" then abort }}
  task hear -> said: Text {{ by: ear reads: [memo] goal: "Names: Ana, Friday" ensure said.ends_with("Friday?") }}
  task answer -> reply: Text {{ goal: "Answer this memo: {{said}}" ensure reply.words <= 30 }}
  task say -> spoken: Audio {{ by: voice goal: "{{reply}}" ensure spoken.ends_with(".wav") }}
  task draw -> cover: Image {{ by: brush goal: "A paper card for: {{said}}" ensure cover.exists }}
  ensure cover.exists
  return Card {{ said: said, reply: reply, spoken: spoken, cover: cover }}
}}"#,
        serve("ear"),
        serve("writer"),
        serve("voice"),
        serve("brush"),
    );
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let journal = dir.join("run.jsonl");
    let r = Engine::live(&p)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({"memo": "memo.wav"}), &json!({}), "owner")
        .unwrap();
    let Outcome::Done(card) = &r.outcome else {
        panic!("{:?}", r.outcome)
    };
    // What was heard, with the blanks around it gone.
    assert_eq!(card["said"], "Can we move the meeting to Friday?");
    assert_eq!(card["reply"], "Of course, Friday works well for me!");
    // A recording and a picture: files the engine wrote, where it was told
    // to, named by the task, and what the server answered byte for byte.
    let spoken = std::path::Path::new(card["spoken"].as_str().unwrap());
    let cover = std::path::Path::new(card["cover"].as_str().unwrap());
    assert!(
        spoken.starts_with(leash::real::path(&files).unwrap()),
        "{spoken:?}"
    );
    assert!(spoken
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("say-"));
    assert_eq!(spoken.extension().unwrap(), "wav");
    assert_eq!(cover.extension().unwrap(), "png");
    assert_eq!(&std::fs::read(spoken).unwrap()[..4], b"RIFF");
    assert_eq!(&std::fs::read(cover).unwrap()[..8], b"\x89PNG\r\n\x1a\n");

    let sent_all = sent(&log);
    let to =
        |mode: &str| -> Vec<&Value> { sent_all.iter().filter(|s| s["mode"] == mode).collect() };
    // One request a task, each at the address of its kind.
    let [heard] = to("ear")[..] else {
        panic!("{sent_all:?}")
    };
    assert_eq!(heard["path"], "/v1/audio/transcriptions");
    assert!(heard["type"]
        .as_str()
        .unwrap()
        .starts_with("multipart/form-data; boundary="));
    let body = heard["body"].as_str().unwrap();
    // The recording itself goes, under its own name, with what the agent
    // and the task say of it.
    assert!(body.contains("name=\"file\"; filename=\"memo.wav\""));
    assert!(body.contains(&String::from_utf8_lossy(&memo).to_string()));
    assert!(body.contains("name=\"language\"\r\n\r\nen\r\n"));
    assert!(body.contains("name=\"prompt\"\r\n\r\nNames: Ana, Friday\r\n"));
    assert!(body.contains("name=\"model\"\r\n\r\near.bin\r\n"));
    // `{model}` in its `serve` was the file of the program's folder.
    assert!(heard["args"][0].as_str().unwrap().ends_with("ear.bin"));

    let [said] = to("voice")[..] else {
        panic!("{sent_all:?}")
    };
    assert_eq!(said["path"], "/v1/audio/speech");
    let asked: Value = serde_json::from_str(said["body"].as_str().unwrap()).unwrap();
    assert_eq!(asked["input"], "Of course, Friday works well for me!");
    assert_eq!(asked["voice"], "ana");
    assert_eq!(asked["response_format"], "wav");

    let [drawn] = to("brush")[..] else {
        panic!("{sent_all:?}")
    };
    assert_eq!(drawn["path"], "/v1/images/generations");
    let asked: Value = serde_json::from_str(drawn["body"].as_str().unwrap()).unwrap();
    assert_eq!(
        asked["prompt"],
        "A paper card for: Can we move the meeting to Friday?"
    );
    assert_eq!(asked["size"], "256x256");
    assert_eq!(asked["n"], 1);
    // The model that writes was asked in words, as ever.
    assert!(to("writer")
        .iter()
        .all(|s| s["path"] == "/v1/chat/completions"));
    assert!(!to("writer").is_empty());

    // The journal holds the paths; a run read back from it asks no server.
    let before = sent(&log).len();
    let again = Engine::live(&p)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({"memo": "memo.wav"}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(again.outcome, Outcome::Done(ref v) if v == card),
        "{:?}",
        again.outcome
    );
    assert_eq!(sent(&log).len(), before);

    // An answer that is not a picture is not handed in: the attempt fails,
    // is made again, and the task's `on fail` is played.
    let junk = src.replace(&serve("brush"), &serve("junk"));
    std::fs::write(dir.join("main.leash"), &junk).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let journal = dir.join("junk.jsonl");
    let r = Engine::live(&p)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({"memo": "memo.wav"}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Failed(_)), "{:?}", r.outcome);
    let told = std::fs::read_to_string(&journal).unwrap();
    assert!(
        told.contains("that are not a picture: not a picture at all"),
        "{told}"
    );
    assert_eq!(sent(&log).iter().filter(|s| s["mode"] == "junk").count(), 2);

    // A recording that is not there is said before any server is asked.
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let journal = dir.join("gone.jsonl");
    let before = sent(&log).len();
    let r = Engine::live(&p)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({"memo": "elsewhere.wav"}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Failed(_)), "{:?}", r.outcome);
    let told = std::fs::read_to_string(&journal).unwrap();
    assert!(
        told.contains("`memo` is elsewhere.wav, and there is no such file"),
        "{told}"
    );
    assert_eq!(sent(&log).len(), before);
}

/// A server on a local port that answers each request with what `answer`
/// says of its first line and body, and keeps the first lines and headers.
fn served(
    answer: impl Fn(&str, &[u8]) -> (String, Vec<u8>) + Send + 'static,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let first = head.lines().next().unwrap_or_default().to_string();
            sink.lock().unwrap().push(head);
            let (ctype, reply) = answer(&first, &body);
            let mut out = &stream;
            write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                reply.len()
            )
            .unwrap();
            out.write_all(&reply).unwrap();
        }
    });
    (url, seen)
}

#[test]
fn a_service_that_speaks_that_api_is_asked_with_its_key() {
    let (url, seen) = served(|first, _| {
        if first.contains("/audio/speech") {
            (
                "audio/mpeg".into(),
                b"ID3\x04\0\0\0\0\0\0 an mp3, since that is what it answers".to_vec(),
            )
        } else {
            (
                "application/json".into(),
                json!({"text": "Bonjour"}).to_string().into_bytes(),
            )
        }
    });
    std::env::set_var("STUDIO_TEST_KEY", "sk-studio");
    let dir = scratch("service");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("memo.mp3"), b"ID3 a memo").unwrap();
    std::fs::write(
        dir.join("main.leash"),
        format!(
            r#"
use roles {{ owner }}
agent ear   {{ provider: openai url: "{url}/v1" key: STUDIO_TEST_KEY model: "whisper-1" does: speech_to_text }}
agent voice {{ provider: openai url: "{url}/v1" key: STUDIO_TEST_KEY model: "tts-1" does: text_to_speech }}
workflow main(memo: Audio) -> Audio {{
  on fail {{ retry 0 then notify owner "x" then abort }}
  task hear -> said: Text {{ by: ear reads: [memo] ensure said.exists }}
  task say -> spoken: Audio {{ by: voice goal: "{{said}}, again" ensure spoken.exists }}
  ensure spoken.exists
  return spoken
}}"#
        ),
    )
    .unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    // The same test binary sets where files go in another test: both land
    // in a folder of this process, whichever is set.
    let r = Engine::live(&p)
        .journal(dir.join("run.jsonl").to_str().unwrap())
        .run(
            None,
            &json!({"memo": dir.join("memo.mp3").to_str().unwrap()}),
            &json!({}),
            "owner",
        )
        .unwrap();
    let Outcome::Done(spoken) = &r.outcome else {
        panic!("{:?}", r.outcome)
    };
    // The file is named by what it is, not by what was asked for.
    let spoken = spoken.as_str().unwrap();
    assert!(spoken.ends_with(".mp3"), "{spoken}");
    assert!(std::fs::read(spoken).unwrap().starts_with(b"ID3"));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].starts_with("POST /v1/audio/transcriptions"));
    assert!(seen[1].starts_with("POST /v1/audio/speech"));
    for head in seen.iter() {
        assert!(
            head.to_lowercase()
                .contains("authorization: bearer sk-studio"),
            "{head}"
        );
    }
}

#[test]
fn a_model_of_two_files_is_fetched_whole_and_served_with_both() {
    // A stand-in for the hub: the list of a repository, and its files.
    let (hub, asked) = served(|first, _| {
        let path = first
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_string();
        if path.starts_with("/api/models/") {
            (
                "application/json".into(),
                json!({"siblings": [
                    {"rfilename": "README.md"},
                    {"rfilename": "voice-F32.gguf"},
                    {"rfilename": "voice-Q8_0.gguf"},
                    {"rfilename": "mmproj-voice-F32.gguf"},
                ]})
                .to_string()
                .into_bytes(),
            )
        } else {
            (
                "application/octet-stream".into(),
                format!("the bytes of {path}").into_bytes(),
            )
        }
    });
    let dir = scratch("two-files");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("serve.py"), SERVER).unwrap();
    let log = dir.join("sent.jsonl");
    std::env::set_var("LEASH_HUB_URL", &hub);
    std::env::set_var("LEASH_MODELS", dir.join("cache"));
    std::fs::write(
        dir.join("main.leash"),
        format!(
            r#"
use roles {{ owner }}
agent voice {{
  provider: local
  model: hub::text_to_speech("someone/voice-GGUF", "voice-F32*", "mmproj-*")
  serve: "python3 {} {{port}} {} voice {{model}} {{with}}"
}}
workflow main(line: Text) -> Audio {{
  agent: voice
  on fail {{ retry 0 then notify owner "x" then abort }}
  task say -> spoken: Audio {{ goal: "{{line}}" ensure spoken.exists }}
  ensure spoken.exists
  return spoken
}}"#,
            dir.join("serve.py")
                .display()
                .to_string()
                .replace('\\', "/"),
            log.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = Engine::live(&p)
        .journal(dir.join("run.jsonl").to_str().unwrap())
        .run(None, &json!({"line": "Good morning"}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    // Both files were fetched, each once, and the server was given both.
    let fetched: Vec<String> = asked
        .lock()
        .unwrap()
        .iter()
        .filter_map(|h| h.split_whitespace().nth(1).map(String::from))
        .filter(|p| p.contains("/resolve/"))
        .collect();
    assert_eq!(fetched.len(), 2, "{fetched:?}");
    assert!(fetched.iter().any(|p| p.ends_with("/voice-F32.gguf")));
    assert!(fetched
        .iter()
        .any(|p| p.ends_with("/mmproj-voice-F32.gguf")));
    let said = &sent(&log)[0];
    let (model, with) = (
        said["args"][0].as_str().unwrap(),
        said["args"][1].as_str().unwrap(),
    );
    assert!(
        std::path::Path::new(model).ends_with("someone/voice-GGUF/voice-F32.gguf"),
        "{model}"
    );
    assert!(
        std::path::Path::new(with).ends_with("someone/voice-GGUF/mmproj-voice-F32.gguf"),
        "{with}"
    );
    assert!(std::fs::read_to_string(with)
        .unwrap()
        .starts_with("the bytes of"));

    // A `serve` that takes a second file, for a model that has none.
    refused_at_run(
        &dir,
        r#"
use roles { owner }
agent voice {
  provider: local
  model: hub::text_to_speech("someone/voice-GGUF", "voice-F32*")
  serve: "python3 serve.py {port} {model} {with}"
}
workflow main(line: Text) -> Audio {
  agent: voice
  on fail { retry 0 then notify owner "x" then abort }
  task say -> spoken: Audio { goal: "{line}" ensure spoken.exists }
  ensure spoken.exists
  return spoken
}"#,
        "its `serve` takes a second file (`{with}`), and its model has none",
    );
}

/// A program that compiles, and whose run fails for `why`.
fn refused_at_run(dir: &std::path::Path, src: &str, why: &str) {
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let journal = dir.join("refused.jsonl");
    let _ = std::fs::remove_file(&journal);
    let r = Engine::live(&p)
        .journal(journal.to_str().unwrap())
        .run(None, &json!({"line": "Good morning"}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Failed(_)), "{:?}", r.outcome);
    let told = std::fs::read_to_string(&journal).unwrap();
    assert!(told.contains(why), "{told}");
}

#[test]
fn the_example_plays_and_names_its_four_models() {
    let p = Program::load("examples/studio").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert_eq!(reports.len(), 3);
    for r in reports {
        assert!(r.failures.is_empty(), "{}", r.failures.join("\n"));
    }
    let kinds: Vec<Kind> = p
        .file
        .agents
        .iter()
        .map(|a| a.does.unwrap_or(Kind::Text))
        .collect();
    assert_eq!(
        kinds,
        [
            Kind::SpeechToText,
            Kind::Text,
            Kind::TextToSpeech,
            Kind::TextToImage
        ]
    );
}
