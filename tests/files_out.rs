//! A file sent to a service: an input of an `api` tool that is an `Image`, a
//! `File`... goes as the file it is, and not as the path it has here.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nthe rest of it";

/// What came: the request line, its media type, its body.
type Came = Arc<Mutex<Vec<(String, String, Vec<u8>)>>>;

/// A service that answers `answers` one after the other, the last for ever.
fn service(answers: Vec<String>) -> (String, Came) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", at.local_addr().unwrap().port());
    let came: Came = Default::default();
    let kept = came.clone();
    std::thread::spawn(move || {
        for (i, s) in at.incoming().flatten().enumerate() {
            let mut r = BufReader::new(&s);
            let (mut first, mut kind, mut length) = (String::new(), String::new(), 0);
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let low = line.to_ascii_lowercase();
                if let Some(v) = low.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if low.starts_with("content-type:") {
                    kind = line[13..].trim().to_string();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            r.read_exact(&mut body).unwrap();
            let first = first.trim().trim_end_matches(" HTTP/1.1").to_string();
            kept.lock().unwrap().push((first, kind, body));
            let answer = &answers[i.min(answers.len() - 1)];
            let mut out = &s;
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (url, came)
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("leash-files-out-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("cat.png"), PNG).unwrap();
    std::fs::write(dir.join("note.txt"), "hello").unwrap();
    std::fs::write(dir.join("odd.png"), "no picture").unwrap();
    std::fs::write(dir.join(".env"), "KEY=1").unwrap();
    dir
}

fn play(dir: &std::path::Path, src: &str, workflow: &str, inputs: Value) -> (Outcome, Vec<Value>) {
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let p = Program::load(&dir.to_string_lossy()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let journal = dir.join("run.jsonl").to_string_lossy().to_string();
    let _ = std::fs::remove_file(&journal);
    let out = Engine::live(&p)
        .without_sleeping()
        .journal(&journal)
        .run(Some(workflow), &inputs, &json!({}), "owner")
        .unwrap()
        .outcome;
    let events = std::fs::read_to_string(&journal).unwrap();
    let events = events.lines().map(|l| serde_json::from_str(l).unwrap());
    (out, events.collect())
}

fn store(url: &str) -> String {
    format!(
        r#"
use roles {{ owner }}
api store {{
  url: "{url}"
  tool put_photo(id: Int, photo: Image, size: Text) -> Text put "/photos/{{id}}" body photo "Stores a photo."
  tool share(channel: Text, files: List<File>, n: Int, why: Text?) -> Text post "/files" "Posts files."
  tool link(photo: Image) -> Text post "/links" "Links a photo."
}}
workflow one(photo: Image) -> Text {{ call put_photo(id: 3, photo: photo, size: "big") -> s: Text  return s }}
workflow many(files: List<File>) -> Text {{ call share(channel: "ops", files: files, n: 2, why: none) -> s: Text  return s }}
workflow known(photo: Image) -> Text {{ call link(photo: photo) -> s: Text  return s }}
"#
    )
}

#[test]
fn a_file_is_sent_itself() {
    let (url, came) = service(vec!["\"ok\"".into()]);
    let dir = folder("sent");
    let (out, _) = play(&dir, &store(&url), "one", json!({"photo": "cat.png"}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let files = json!({"files": ["cat.png", "note.txt"]});
    let (out, _) = play(&dir, &store(&url), "many", files);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    // One known by its address is sent as that.
    let at = json!({"photo": "https://pictures.example/cat.png"});
    let (out, _) = play(&dir, &store(&url), "known", at.clone());
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let came = came.lock().unwrap();
    assert_eq!(came[0].0, "PUT /photos/3?size=big");
    assert_eq!(
        (came[0].1.as_str(), came[0].2.as_slice()),
        ("image/png", PNG)
    );
    let (line, kind, body) = &came[1];
    assert_eq!(line, "POST /files");
    let boundary = kind.strip_prefix("multipart/form-data; boundary=").unwrap();
    let body = String::from_utf8_lossy(body).replace(boundary, "B");
    let picture = String::from_utf8_lossy(PNG);
    let part = |head: &str, what: &str| {
        format!("--B\r\ncontent-disposition: form-data; {head}\r\n\r\n{what}\r\n")
    };
    let whole = [
        part("name=\"channel\"", "ops"),
        part(
            "name=\"files\"; filename=\"cat.png\"\r\ncontent-type: image/png",
            &picture,
        ),
        part(
            "name=\"files\"; filename=\"note.txt\"\r\ncontent-type: text/plain",
            "hello",
        ),
        part("name=\"n\"", "2"),
        "--B--\r\n".to_string(),
    ];
    // The parts in whatever order the inputs are kept in.
    for p in &whole {
        assert!(body.contains(p.as_str()), "no {p:?} in {body:?}");
    }
    assert_eq!(body.len(), whole.iter().map(String::len).sum::<usize>());
    assert_eq!(came[2].1, "application/json");
    assert_eq!(serde_json::from_slice::<Value>(&came[2].2).unwrap(), at);
}

#[test]
fn what_is_no_such_file_is_not_sent() {
    let (url, came) = service(vec!["\"ok\"".into()]);
    let dir = folder("refused");
    for (workflow, inputs, why) in [
        (
            "one",
            json!({"photo": "odd.png"}),
            "is a text file, not the `Image` that is sent",
        ),
        ("one", json!({"photo": "gone.png"}), "is not there"),
        (
            "one",
            json!({"photo": "https://a.example/x.png"}),
            "this is the address of one",
        ),
        (
            "many",
            json!({"files": ["note.txt", ".env"]}),
            "is never sent",
        ),
        ("many", json!({"files": ["run.jsonl"]}), "is never sent"),
    ] {
        let (out, _) = play(&dir, &store(&url), workflow, inputs);
        assert!(
            matches!(&out, Outcome::Failed(m) if m.contains(why)),
            "{out:?}\nnot: {why}"
        );
    }
    assert!(came.lock().unwrap().is_empty());
}

/// A page may tell an agent to send another file than those it works on.
#[test]
fn an_agent_sends_the_files_it_was_given() {
    let (url, came) = service(vec!["\"stored\"".into()]);
    let dir = folder("agent");
    let elsewhere = folder("elsewhere").join("cat.png");
    let turn = |tool: &str, args: Value| {
        json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
            {"id": "c", "type": "function", "function": {"name": tool, "arguments": args.to_string()}}]}}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1}})
        .to_string()
    };
    let (model, asked) = service(vec![
        turn("put_photo", json!({"id": 1, "photo": elsewhere})),
        turn("put_photo", json!({"id": 2, "photo": "cat.png"})),
        turn("submit", json!({"said": "stored"})),
    ]);
    let src = format!(
        r#"
use roles {{ owner }}
agent clerk {{ provider: openai url: "{model}/v1" model: "m" }}
api store {{
  url: "{url}"
  tool put_photo(id: Int, photo: Image) -> Text put "/photos/{{id}}" body photo "Stores a photo."
}}
workflow main() -> Text {{
  agent: clerk
  on fail {{ retry 0 notify owner "x" abort }}
  task store_it -> said: Text {{ goal: "Store it." tools: [put_photo] ensure said.exists }}
  return said
}}
"#
    );
    let (out, events) = play(&dir, &src, "main", json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let came = came.lock().unwrap();
    assert_eq!(came.len(), 1, "{:?}", came[0].0);
    assert_eq!(came[0].0, "PUT /photos/2");
    let denied: Vec<&Value> = events
        .iter()
        .filter(|e| e["kind"] == "tool.denied")
        .collect();
    assert_eq!(denied.len(), 1);
    let told = String::from_utf8_lossy(&asked.lock().unwrap()[1].2).to_string();
    assert!(
        told.contains("nor one this task was given: it is not sent"),
        "{told}"
    );
}

/// Nor is the name of a file that is not there a file handed in.
#[test]
fn a_made_up_file_is_not_handed_in() {
    let dir = folder("made-up");
    let turn = |path: &str| {
        let args = json!({"said": path}).to_string();
        json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
            {"id": "c", "type": "function", "function": {"name": "submit", "arguments": args}}]}}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1}})
        .to_string()
    };
    let (model, asked) = service(vec![turn("answer.wav"), turn("cat.png")]);
    let src = format!(
        r#"
use roles {{ owner }}
agent clerk {{ provider: openai url: "{model}/v1" model: "m" }}
workflow main() -> File {{
  agent: clerk
  on fail {{ retry 1 notify owner "x" abort }}
  task pick -> said: File {{ goal: "Which file is it?" ensure said.exists }}
  return said
}}
"#
    );
    let (out, _) = play(&dir, &src, "main", json!({}));
    assert!(
        matches!(&out, Outcome::Done(v) if v == "cat.png"),
        "{out:?}"
    );
    let told = String::from_utf8_lossy(&asked.lock().unwrap()[1].2).to_string();
    assert!(told.contains("that is not there"), "{told}");
}

#[test]
fn what_the_compiler_refuses_of_a_file() {
    for (tool, why) in [
        (
            "tool a(photo: Image) -> Text get \"/up\" \"x\"",
            "`photo` is a file, which is sent in the body of a request, and a `get` has none",
        ),
        (
            "tool a(card: Card) -> Text post \"/up\" \"x\"",
            "`card` holds a file inside another value",
        ),
        (
            "tool a(photo: Image?) -> Text post \"/up\" body photo \"x\"",
            "`photo` may be none, and the request has a body",
        ),
    ] {
        let src = format!("use roles {{ owner }}\ntype Card {{ name: Text, photo: Image }}\napi store {{ url: \"http://127.0.0.1:9\"\n  {tool}\n}}\nmain() {{ return \"x\" }}\n");
        let said = match Program::parse(&src) {
            Ok(_) => panic!("accepted:\n{src}"),
            Err(e) => e.join("\n"),
        };
        assert!(said.contains(why), "{said}\nnot: {why}");
    }
}
