//! Files a model sees: what a task reads (`reads:`) and what a tool hands
//! back, sent to each provider as the file itself where it takes it, and
//! in another form where it does not. Every request body is the one a
//! fake server received: no network.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn media(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/files/media")
        .join(name)
        .to_string_lossy()
        .to_string()
}

fn parse(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

/// A program in a folder of its own, so that what the engine writes under
/// `out/` stays there.
fn project(name: &str, src: &str) -> (Program, PathBuf) {
    let dir = std::env::temp_dir().join(format!("leash-seen-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    (p, dir)
}

fn journal(name: &str) -> String {
    let p = std::env::temp_dir().join(format!("leash-seen-{}-{name}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p.to_string_lossy().into()
}

fn events(path: &str) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// What a fake server was asked: the path, and the body as JSON (Null when
/// it is not JSON).
type Asked = Arc<Mutex<Vec<(String, Value)>>>;

/// A server that answers each request from `answer` (the path and the
/// body in, the content type and the bytes out), and keeps what it was asked.
fn server(answer: impl Fn(&str, &Value) -> (String, Vec<u8>) + Send + 'static) -> (String, Asked) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen: Asked = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            let mut first = String::new();
            reader.read_line(&mut first).unwrap_or(0);
            let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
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
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let (ctype, reply) = answer(&path, &body);
            sink.lock().unwrap().push((path, body));
            let mut out = &stream;
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\nmcp-session-id: s\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                reply.len()
            );
            let _ = out.write_all(&reply);
        }
    });
    (url, seen)
}

fn json_reply(v: Value) -> (String, Vec<u8>) {
    ("application/json".into(), v.to_string().into_bytes())
}

/// An Anthropic server: it calls `first` once if given, then hands in.
fn anthropic(first: Option<&'static str>) -> (String, Asked) {
    server(move |_, body| {
        let called = body["messages"].to_string().contains("tool_result");
        let block = match first {
            Some(tool) if !called => {
                json!({"type": "tool_use", "id": "t1", "name": tool, "input": {}})
            }
            _ if body["output_config"]["format"].is_object() => {
                json!({"type": "text", "text": "{\"answer\": \"a cat on a mat\"}"})
            }
            _ => {
                json!({"type": "tool_use", "id": "t2", "name": "submit", "input": {"answer": "a cat on a mat"}})
            }
        };
        json_reply(json!({"content": [block], "stop_reason": "end_turn",
            "usage": {"input_tokens": 9, "output_tokens": 4}}))
    })
}

/// An OpenAI server: it calls `first` once if given, then hands in; a
/// recording sent to be written down is answered in words.
fn openai(first: Option<&'static str>) -> (String, Asked) {
    server(move |path, body| {
        if path.ends_with("/audio/transcriptions") {
            return json_reply(json!({"text": "turn left at the mill"}));
        }
        let called = body["messages"].to_string().contains("\"tool\"");
        let (name, args) = match first {
            Some(tool) if !called => (tool, "{}"),
            _ => ("submit", "{\"answer\": \"a cat on a mat\"}"),
        };
        json_reply(
            json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
            {"id": "c1", "type": "function", "function": {"name": name, "arguments": args}}]},
            "finish_reason": "tool_calls"}], "usage": {"prompt_tokens": 9, "completion_tokens": 4}}),
        )
    })
}

fn look(agents: &str, agent: &str, inputs: &str, reads: &str) -> String {
    format!(
        r#"use roles {{ owner }}
{agents}
workflow main({inputs}) -> Text {{
  agent: {agent}
  on fail {{ retry 0  notify owner "x"  abort }}
  task look -> answer: Text {{
    reads: [{reads}]
    goal: "Say what you see"
    ensure answer.words >= 1
  }}
  return answer
}}
"#
    )
}

fn done(p: &Program, inputs: Value, j: &str) {
    let r = Engine::live(p)
        .journal(j)
        .run(None, &inputs, &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(r.outcome, Outcome::Done(_)),
        "{:?}\n{:#?}",
        r.outcome,
        events(j)
            .iter()
            .filter(|e| e["kind"] == "task.attempt_failed")
            .collect::<Vec<_>>()
    );
}

fn user_blocks(body: &Value) -> Vec<Value> {
    body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "user")
        .unwrap()["content"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

// ================================================================ types

#[test]
fn the_file_types_are_types_and_hold_their_values_to_their_kind() {
    let src = look(
        r#"agent w { provider: http url: "http://w.invalid" }"#,
        "w",
        "clip: Video, paper: Document, part: Model3D, any: File, shots: List<Image>",
        "clip, paper, part, any, shots",
    );
    let p = parse(&src);
    // A video's path is a video; a picture's is not.
    let r = Engine::new(&p, leash::host::NoHost).run(
        None,
        &json!({"clip": "a.png", "paper": "a.pdf", "part": "a.glb", "any": "x", "shots": []}),
        &json!({}),
        "owner",
    );
    let failed = match r {
        Err(e) => e,
        Ok(r) => format!("{:?}", r.outcome),
    };
    assert!(failed.contains("clip"), "{failed}");
    // Any of them is a `File`.
    parse(
        &look(
            r#"agent w { provider: http url: "http://w.invalid" }"#,
            "w",
            "shot: Image",
            "shot",
        )
        .replace("return answer", "let f: File = shot\n  return answer"),
    );
}

#[test]
fn what_a_model_can_never_be_shown_is_refused_where_the_program_is_read() {
    let eyes = r#"agent eyes { provider: anthropic model: "m" url: "http://a.invalid" }"#;
    // A recording, to a provider that is not sent recordings, with nobody
    // to write it down.
    let e = refused(&look(eyes, "eyes", "memo: Audio", "memo"));
    assert!(e.contains("memo") && e.contains("hears:"), "{e}");
    let e = refused(&look(eyes, "eyes", "memos: List<Audio>", "memos"));
    assert!(e.contains("hears:"), "{e}");
    // With an agent that hears, it is accepted.
    let ear =
        r#"agent ear { provider: openai does: speech_to_text model: "w" url: "http://e.invalid" }"#;
    parse(&look(
        &format!("{ear}\nagent eyes {{ provider: anthropic model: \"m\" url: \"http://a.invalid\" hears: ear }}"),
        "eyes",
        "memo: Audio",
        "memo",
    ));
    // `hears:` names a model that hears.
    let e = refused(&look(
        "agent eyes { provider: anthropic model: \"m\" url: \"http://a.invalid\" hears: eyes }",
        "eyes",
        "shot: Image",
        "shot",
    ));
    assert!(e.contains("speech_to_text"), "{e}");
    // `takes:` says no more than the provider takes.
    let e = refused(&look(
        "agent eyes { provider: anthropic model: \"m\" url: \"http://a.invalid\" takes: [image, audio] }",
        "eyes",
        "shot: Image",
        "shot",
    ));
    assert!(e.contains("not sent a recording"), "{e}");
    let e = refused(&look(
        "agent eyes { provider: anthropic model: \"m\" takes: [smell] }",
        "eyes",
        "shot: Image",
        "shot",
    ));
    assert!(e.contains("takes") && e.contains("smell"), "{e}");
    // An OpenAI model that hears is said to.
    parse(&look(
        r#"agent eyes { provider: openai model: "m" url: "http://o.invalid" takes: [image, audio] }"#,
        "eyes",
        "memo: Audio",
        "memo",
    ));
    // A model sent words only reads the path, as before.
    parse(&look(
        r#"agent w { provider: http url: "http://w.invalid" }"#,
        "w",
        "memo: Audio",
        "memo",
    ));
    // Sizes are sizes.
    let e = refused(&look(
        r#"agent eyes { provider: anthropic model: "m" max_file: "lots" }"#,
        "eyes",
        "shot: Image",
        "shot",
    ));
    assert!(e.contains("max_file"), "{e}");
}

// ================================================================ reads

#[test]
fn anthropic_is_sent_pictures_and_pdfs_as_themselves_and_the_rest_as_text() {
    let (url, asked) = anthropic(None);
    let src = look(
        &format!(r#"agent eyes {{ provider: anthropic model: "m" url: "{url}" }}"#),
        "eyes",
        "shot: Image, paper: Document, notes: Document, part: Model3D, letter: Document",
        "shot, paper, notes, part, letter",
    );
    let p = parse(&src);
    let j = journal("anthropic-reads");
    done(
        &p,
        json!({"shot": media("dot.png"), "paper": media("hello.pdf"), "notes": media("notes.md"),
            "part": media("cube.obj"), "letter": media("letter.docx")}),
        &j,
    );
    let body = asked.lock().unwrap()[0].1.clone();
    let blocks = user_blocks(&body);
    assert_eq!(blocks[0]["type"], "image");
    assert_eq!(blocks[0]["source"]["media_type"], "image/png");
    assert!(blocks[0]["source"]["data"]
        .as_str()
        .unwrap()
        .starts_with("iVBORw0KGgo"));
    assert_eq!(blocks[1]["type"], "document");
    assert_eq!(blocks[1]["title"], "hello.pdf");
    assert_eq!(blocks[1]["source"]["type"], "base64");
    assert_eq!(blocks[1]["source"]["media_type"], "application/pdf");
    assert!(blocks[1]["source"]["data"]
        .as_str()
        .unwrap()
        .starts_with("JVBERi0"));
    let text = blocks.last().unwrap()["text"].as_str().unwrap();
    assert!(text.contains("The meeting moved to Thursday."), "{text}");
    assert!(
        text.contains("3D model `cube.obj` (OBJ): 4 vertices, 2 faces"),
        "{text}"
    );
    assert!(text.contains("x 0..1, y 0..1, z 0..1"), "{text}");
    assert!(
        text.contains("Dear Ana,\nThe order ships Monday."),
        "{text}"
    );
    // The journal names each file, with its digest, and never its bytes.
    let ev = events(&j);
    let turn = ev.iter().find(|e| e["kind"] == "agent.turn").unwrap();
    assert_eq!(turn["data"]["media"], json!(["dot.png", "hello.pdf"]));
    let files = turn["data"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 5);
    let shown: Vec<&str> = files
        .iter()
        .map(|f| f["shown_as"].as_str().unwrap())
        .collect();
    assert_eq!(shown, ["image", "document", "text", "description", "text"]);
    assert_eq!(files[0]["mime"], "image/png");
    assert_eq!(files[0]["size"], 69);
    assert_eq!(files[0]["sha256"].as_str().unwrap().len(), 64);
    let all = std::fs::read_to_string(&j).unwrap();
    assert!(
        !all.contains("iVBORw0KGgo") && !all.contains("JVBERi0"),
        "bytes in the journal"
    );
}

#[test]
fn openai_is_sent_images_files_and_recordings_as_its_api_takes_them() {
    let (url, asked) = openai(None);
    let src = look(
        &format!(
            r#"agent eyes {{ provider: openai model: "m" url: "{url}" takes: [image, pdf, audio] }}"#
        ),
        "eyes",
        "shot: Image, paper: Document, memo: Audio",
        "shot, paper, memo",
    );
    done(
        &parse(&src),
        json!({"shot": media("dot.png"), "paper": media("hello.pdf"), "memo": media("beep.wav")}),
        &journal("openai-reads"),
    );
    let body = asked.lock().unwrap()[0].1.clone();
    let blocks = user_blocks(&body);
    assert_eq!(blocks[0]["type"], "text");
    assert_eq!(blocks[1]["type"], "image_url");
    assert!(blocks[1]["image_url"]["url"]
        .as_str()
        .unwrap()
        .starts_with("data:image/png;base64,iVBOR"));
    assert_eq!(blocks[2]["type"], "file");
    assert_eq!(blocks[2]["file"]["filename"], "hello.pdf");
    assert!(blocks[2]["file"]["file_data"]
        .as_str()
        .unwrap()
        .starts_with("data:application/pdf;base64,JVBERi0"));
    assert_eq!(blocks[3]["type"], "input_audio");
    assert_eq!(blocks[3]["input_audio"]["format"], "wav");
    assert!(blocks[3]["input_audio"]["data"]
        .as_str()
        .unwrap()
        .starts_with("UklGR"));

    // A server of that shape that is not OpenAI's own takes pictures only,
    // unless the agent says: the PDF is sent as its text.
    let (url, asked) = openai(None);
    let src = look(
        &format!(r#"agent eyes {{ provider: openai model: "m" url: "{url}" }}"#),
        "eyes",
        "shot: Image, paper: Document",
        "shot, paper",
    );
    done(
        &parse(&src),
        json!({"shot": media("dot.png"), "paper": media("hello.pdf")}),
        &journal("openai-plain"),
    );
    let body = asked.lock().unwrap()[0].1.clone();
    let blocks = user_blocks(&body);
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    assert!(
        blocks[0]["text"].as_str().unwrap().contains("Hello PDF"),
        "{}",
        blocks[0]
    );
}

#[test]
fn a_recording_is_written_down_by_the_agent_that_hears_once_for_good() {
    let (o_url, o_asked) = openai(None);
    let (a_url, a_asked) = anthropic(None);
    let src = look(
        &format!(
            r#"agent ear {{ provider: openai does: speech_to_text model: "w" url: "{o_url}" }}
agent eyes {{ provider: anthropic model: "m" url: "{a_url}" hears: ear }}"#
        ),
        "eyes",
        "memo: Audio",
        "memo",
    );
    let p = parse(&src);
    let j = journal("heard");
    done(&p, json!({"memo": media("beep.wav")}), &j);
    assert!(o_asked.lock().unwrap()[0]
        .0
        .ends_with("/audio/transcriptions"));
    let body = a_asked.lock().unwrap()[0].1.clone();
    assert!(
        body["messages"][0]["content"]
            .to_string()
            .contains("turn left at the mill"),
        "{body}"
    );
    let ev = events(&j);
    let heard = ev
        .iter()
        .find(|e| e["kind"] == "file.heard")
        .expect("file.heard");
    assert_eq!(heard["data"]["by"], "ear");
    assert_eq!(heard["data"]["text"], "turn left at the mill");
    let turn = ev.iter().find(|e| e["kind"] == "agent.turn").unwrap();
    assert_eq!(turn["data"]["files"][0]["shown_as"], "transcript");
}

#[test]
fn leashs_own_turn_contract_carries_the_files_the_agent_takes() {
    let (url, asked) = server(|_, _| {
        json_reply(json!({"calls": [{"name": "submit", "args": {"answer": "a cat"}}]}))
    });
    let src = look(
        &format!(r#"agent far {{ provider: http url: "{url}" takes: [image] }}"#),
        "far",
        "shot: Image, notes: Document",
        "shot, notes",
    );
    done(
        &parse(&src),
        json!({"shot": media("dot.png"), "notes": media("notes.md")}),
        &journal("custom"),
    );
    let body = asked.lock().unwrap()[0].1.clone();
    let files = &body["messages"][0]["files"];
    assert_eq!(files[0]["name"], "dot.png");
    assert_eq!(files[0]["mime"], "image/png");
    assert_eq!(files[0]["size"], 69);
    assert!(files[0]["data"].as_str().unwrap().starts_with("iVBOR"));
    assert!(body["messages"][0]["text"]
        .as_str()
        .unwrap()
        .contains("The meeting moved to Thursday."));
}

#[test]
fn a_file_that_cannot_be_shown_fails_the_attempt_and_says_why() {
    let (url, _) = anthropic(None);
    let agents = format!(r#"agent eyes {{ provider: anthropic model: "m" url: "{url}" }}"#);
    let p = parse(&look(&agents, "eyes", "any: File", "any"));
    let j = journal("blob");
    let r = Engine::live(&p)
        .journal(&j)
        .run(
            None,
            &json!({"any": media("blob.bin")}),
            &json!({}),
            "owner",
        )
        .unwrap();
    assert!(!matches!(r.outcome, Outcome::Done(_)));
    let ev = events(&j);
    let why = ev
        .iter()
        .find(|e| e["kind"] == "task.attempt_failed")
        .unwrap()["data"]["reason"]
        .to_string();
    assert!(
        why.contains("blob.bin") && why.contains("none of these"),
        "{why}"
    );
    // Over the agent's limit.
    let small = agents.replace("url:", "max_file: \"10 B\" url:");
    let p = parse(&look(&small, "eyes", "shot: Image", "shot"));
    let j = journal("too-big");
    let r = Engine::live(&p)
        .journal(&j)
        .run(
            None,
            &json!({"shot": media("dot.png")}),
            &json!({}),
            "owner",
        )
        .unwrap();
    assert!(!matches!(r.outcome, Outcome::Done(_)));
    let why = events(&j)
        .iter()
        .find(|e| e["kind"] == "task.attempt_failed")
        .unwrap()["data"]["reason"]
        .to_string();
    assert!(why.contains("max_file"), "{why}");
}

#[test]
fn a_video_is_shown_as_stills_where_ffmpeg_is_there() {
    if !leash::seen::has_ffmpeg() {
        eprintln!("skipped: no ffmpeg on PATH");
        return;
    }
    let (url, asked) = anthropic(None);
    let src = look(
        &format!(r#"agent eyes {{ provider: anthropic model: "m" url: "{url}" }}"#),
        "eyes",
        "clip: Video",
        "clip",
    );
    let (p, dir) = project("video", &src);
    let clip = dir.join("clip.mp4");
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=2:size=64x48:rate=5",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&clip)
        .status()
        .unwrap();
    assert!(made.success());
    let j = journal("video");
    done(&p, json!({"clip": clip.to_string_lossy()}), &j);
    let blocks = user_blocks(&asked.lock().unwrap()[0].1);
    let images: Vec<&Value> = blocks.iter().filter(|b| b["type"] == "image").collect();
    assert_eq!(images.len(), 2, "{blocks:?}");
    assert_eq!(images[0]["source"]["media_type"], "image/png");
    let turn = events(&j)
        .into_iter()
        .find(|e| e["kind"] == "agent.turn")
        .unwrap();
    assert_eq!(
        turn["data"]["media"],
        json!(["clip.mp4#1of2", "clip.mp4#2of2"])
    );
    assert_eq!(turn["data"]["files"][0]["shown_as"], "frames");
}

// ================================================================ coming back

fn png_b64() -> String {
    leash::endpoint::base64(&std::fs::read(media("dot.png")).unwrap())
}

/// An MCP server with one tool, `snap`, that answers a few words and a
/// picture.
fn mcp_snap() -> String {
    let pic = png_b64();
    server(move |_, req| {
        let result = match req["method"].as_str().unwrap_or("") {
            "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "t", "version": "0"}}),
            "tools/list" => json!({"tools": [{"name": "snap", "description": "Take a snapshot.", "inputSchema": {"type": "object"}}]}),
            "tools/call" => json!({"content": [{"type": "text", "text": "the snapshot"},
                {"type": "image", "data": pic, "mimeType": "image/png"}], "isError": false}),
            _ => return ("application/json".into(), vec![]),
        };
        json_reply(json!({"jsonrpc": "2.0", "id": req["id"], "result": result}))
    })
    .0
}

fn snapping(agent: &str) -> String {
    format!(
        r#"use roles {{ owner }}
{agent}
tools cam {{ url: "{}"  use: [snap] }}
workflow main() -> Text {{
  agent: eyes
  on fail {{ retry 0  notify owner "x"  abort }}
  task look -> answer: Text {{
    goal: "Take a snapshot and say what it shows"
    tools: [snap]
    ensure answer.words >= 1
  }}
  return answer
}}
"#,
        mcp_snap()
    )
}

#[test]
fn a_picture_a_tool_answers_is_kept_and_shown_back_to_anthropic_in_the_tool_result() {
    let (url, asked) = anthropic(Some("snap"));
    let (p, dir) = project(
        "mcp-anthropic",
        &snapping(&format!(
            r#"agent eyes {{ provider: anthropic model: "m" url: "{url}" }}"#
        )),
    );
    let j = journal("mcp-anthropic");
    done(&p, json!({}), &j);
    let second = asked.lock().unwrap()[1].1.clone();
    let last = second["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let result = &last["content"][0];
    assert_eq!(result["type"], "tool_result");
    let content = result["content"].as_array().expect("blocks");
    let words = content[0]["text"].as_str().unwrap();
    assert!(
        words.contains("the snapshot") && words.replace("\\\\", "/").contains("out/files/snap-"),
        "{words}"
    );
    assert_eq!(content[1]["type"], "image");
    assert!(content[1]["source"]["data"]
        .as_str()
        .unwrap()
        .starts_with("iVBORw0KGgo"));
    // Kept under the program's `out/files/`, and named in the journal.
    let kept: Vec<_> = std::fs::read_dir(dir.join("out/files"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(kept.len(), 1);
    let ev = events(&j);
    let returned = ev.iter().find(|e| e["kind"] == "tool.returned").unwrap();
    assert_eq!(returned["data"]["files"][0]["mime"], "image/png");
    assert_eq!(returned["data"]["files"][0]["shown_as"], "image");
    assert!(!std::fs::read_to_string(&j).unwrap().contains("iVBORw0KGgo"));
}

#[test]
fn a_picture_a_tool_answers_follows_the_tool_message_for_openai() {
    let (url, asked) = openai(Some("snap"));
    let (p, _) = project(
        "mcp-openai",
        &snapping(&format!(
            r#"agent eyes {{ provider: openai model: "m" url: "{url}" }}"#
        )),
    );
    done(&p, json!({}), &journal("mcp-openai"));
    let second = asked.lock().unwrap()[1].1.clone();
    let messages = second["messages"].as_array().unwrap();
    let at = messages
        .iter()
        .position(|m| m["role"] == "tool")
        .expect("a tool message");
    assert!(messages[at]["content"].is_string());
    let after = &messages[at + 1];
    assert_eq!(after["role"], "user");
    assert!(after["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("What `snap` handed back"));
    assert_eq!(after["content"][1]["type"], "image_url");
}

#[test]
fn a_file_an_api_answers_is_kept_and_shown() {
    let bytes = std::fs::read(media("dot.png")).unwrap();
    let (api, _) = server(move |_, _| ("image/png".into(), bytes.clone()));
    let (url, asked) = anthropic(Some("render"));
    let src = format!(
        r#"use roles {{ owner }}
agent eyes {{ provider: anthropic model: "m" url: "{url}" }}
api art {{
  url: "{api}"
  tool render {{
    get "/render"
    describe: "Render the scene"
    input {{ }}
  }}
}}
workflow main() -> Text {{
  agent: eyes
  on fail {{ retry 0  notify owner "x"  abort }}
  task look -> answer: Text {{
    goal: "Render the scene and say what it shows"
    tools: [render]
    ensure answer.words >= 1
  }}
  return answer
}}
"#
    );
    let (p, dir) = project("api-file", &src);
    done(&p, json!({}), &journal("api-file"));
    let second = asked.lock().unwrap()[1].1.clone();
    let last = second["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["content"][0]["content"][1]["type"], "image");
    let kept: Vec<_> = std::fs::read_dir(dir.join("out/files"))
        .unwrap()
        .flatten()
        .collect();
    assert!(kept[0].file_name().to_string_lossy().ends_with(".png"));
}

// ================================================================ the engine's reading

#[test]
fn a_3d_model_is_described_by_its_numbers_and_its_text() {
    let gltf = std::fs::read(media("triangle.gltf")).unwrap();
    let (about, form) = leash::seen::model_text("triangle.gltf", &gltf).unwrap();
    assert!(
        about.contains("1 meshes") && about.contains("3 vertices, 1 triangles"),
        "{about}"
    );
    assert!(about.contains("x 0..1, y 0..2, z 0..0"), "{about}");
    // The data written in it is left out of its text.
    let form = form.unwrap();
    assert!(
        form.contains("(data written in the file") && !form.contains("AAAAAAAA"),
        "{form}"
    );
    let docx = std::fs::read(media("letter.docx")).unwrap();
    assert_eq!(
        leash::seen::office_text("letter.docx", &docx).unwrap(),
        "Dear Ana,\nThe order ships Monday."
    );
}

/// A file within a record is one the task reads: it is shown, not only named.
#[test]
fn a_file_inside_a_record_is_shown_once_with_the_rest() {
    let (url, asked) = anthropic(None);
    let agents = format!(
        r#"type Claim {{ who: Text, photo: Image, more: List<Page>, note: Document? }}
type Page {{ n: Int, scan: Image }}
agent eyes {{ provider: anthropic model: "m" url: "{url}" }}"#
    );
    let p = parse(&look(
        &agents,
        "eyes",
        "claim: Claim, all: List<Page>",
        "claim, all",
    ));
    let dot = media("dot.png");
    let page = |n: i64| json!({"n": n, "scan": dot});
    done(
        &p,
        json!({
            "claim": {"who": "ana", "photo": dot, "more": [page(1), page(2)], "note": null},
            "all": [page(3)],
        }),
        &journal("in-record"),
    );
    let asked = asked.lock().unwrap();
    let blocks = user_blocks(&asked[0].1);
    let shown = blocks.iter().filter(|b| b["type"] == "image").count();
    assert_eq!(shown, 1, "one file, named four times: {blocks:#?}");
}

/// What the agent's model is not given within a record is refused where the
/// program is read, with what to do instead.
#[test]
fn a_recording_inside_a_record_is_refused_with_what_to_do() {
    let agents = r#"type Claim { who: Text, call: Audio }
agent eyes { provider: anthropic model: "m" }"#;
    let why = refused(&look(agents, "eyes", "claim: Claim", "claim"));
    assert!(why.contains("claim.call"), "{why}");
    assert!(why.contains("above the task"), "{why}");
}
