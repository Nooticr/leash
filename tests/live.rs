//! Every model of the catalogue, run for real: fetched from the hub, served
//! on this machine by its server, and asked one task of its kind.
//!
//! Not played by `cargo test`: it downloads some 25 GB and takes an hour.
//!
//!   cargo test --test live -- --ignored --nocapture
//!   LEASH_LIVE_ONLY=qwen_0_5b,whisper_tiny cargo test --test live -- --ignored --nocapture
//!
//! `LEASH_LIVE_CLEAN=yes` removes each model it had to fetch once it has
//! been played. `LEASH_LIVE_REPORT=<file>` writes a line a model.

use leash::catalogue::{Kind, MODELS};
use leash::{Engine, Outcome, Program};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Instant;

const LINE: &str = "Good morning, and welcome to the team.";

fn program(kind: Kind, path: &str) -> String {
    let head = format!("use roles {{ owner }}\nagent it {{ provider: local model: {path} }}\n");
    let body = match kind {
        Kind::Text => {
            r#"workflow main(name: Text) -> Text {
  agent: it
  on fail { retry 2 then notify owner "x" then abort }
  task welcome -> note: Text {
    goal: "Write one short sentence that welcomes {name} to the team."
    ensure note.contains(name)   else "the sentence names {name}"
    ensure note.words <= 40      else "at most forty words"
  }
  ensure note.exists
  return note
}"#
        }
        Kind::SpeechToText => {
            r#"workflow main(memo: Audio) -> Text {
  agent: it
  on fail { retry 0 then notify owner "x" then abort }
  task hear -> said: Text { reads: [memo] ensure said.lower.contains("morning") }
  ensure said.exists
  return said
}"#
        }
        Kind::TextToSpeech => {
            r#"workflow main(line: Text) -> Audio {
  agent: it
  on fail { retry 0 then notify owner "x" then abort }
  task say -> spoken: Audio { goal: "{line}" ensure spoken.exists }
  ensure spoken.exists
  return spoken
}"#
        }
        // An embedding model does no task: `meant` asks it for a source.
        Kind::Embedding => "",
        Kind::TextToImage => {
            r#"workflow main(line: Text) -> Image {
  agent: it
  on fail { retry 0 then notify owner "x" then abort }
  task draw -> picture: Image { goal: "A red apple on a wooden table" ensure picture.exists }
  ensure picture.exists
  return picture
}"#
        }
    };
    head + body
}

/// An embedding model, asked which of three passages answers a question
/// that shares none of their words: the refund passage, or it failed.
fn meant(dir: &Path, path: &str) -> Result<String, String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("kb")).unwrap();
    std::fs::write(
        dir.join("kb/policies.md"),
        "# Refunds\n\nA refund is paid back to the card used, within five working days.\n\n\
         # Shipping\n\nParcels leave the warehouse the day after the order.\n\n\
         # Opening hours\n\nThe shop is open from nine to six, Monday to Saturday.\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.leash"),
        format!(
            "agent it {{ provider: local model: {path} }}\n\
             knowledge kb {{ from: \"kb/*.md\" index: meaning by it }}\n"
        ),
    )
    .unwrap();
    let p = Program::load(dir.to_str().unwrap()).map_err(|e| e.join("\n"))?;
    let k = p.file.knowledge.first().ok_or("no knowledge source")?;
    let agent = p.file.agents.first().ok_or("no agent")?;
    let mut host = leash::live::LiveHost::new(&p.file);
    let hits = leash::knowledge::search_meaning(k, "When do I get my cash back?", 1, &mut |t| {
        leash::host::Host::embed(&mut host, agent, t)
    })?;
    let top = hits.first().ok_or("no passage")?;
    if !top.chunk.text.contains("refund") {
        return Err(format!("found {:?} first", top.chunk.text));
    }
    Ok(format!("found the refund passage ({:.2})", top.score))
}

/// One program, one run: what it handed in, or why it did not.
fn play(dir: &Path, src: &str, inputs: serde_json::Value) -> Result<String, String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let p = Program::load(dir.to_str().unwrap()).map_err(|e| e.join("\n"))?;
    let journal = dir.join("run.jsonl");
    let r = Engine::live(&p).journal(journal.to_str().unwrap()).run(
        None,
        &inputs,
        &json!({}),
        "owner",
    )?;
    match r.outcome {
        Outcome::Done(v) => Ok(v
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| v.to_string())),
        Outcome::Failed(why) => {
            let told = std::fs::read_to_string(&journal).unwrap_or_default();
            let last: Vec<&str> = told
                .lines()
                .filter(|l| l.contains("failed") || l.contains("error"))
                .collect();
            Err(format!(
                "{why}\n    {}",
                last[last.len().saturating_sub(3)..].join("\n    ")
            ))
        }
        other => Err(format!("{other:?}")),
    }
}

#[test]
#[ignore = "downloads every model of the catalogue and runs each for real"]
fn every_model_of_the_catalogue_runs() {
    let only: Vec<String> = std::env::var("LEASH_LIVE_ONLY")
        .map(|v| v.split(',').map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    let clean = std::env::var("LEASH_LIVE_CLEAN").is_ok_and(|v| v == "yes");
    let report = std::env::var_os("LEASH_LIVE_REPORT").map(PathBuf::from);
    let root = std::env::temp_dir().join(format!("leash-live-{}", std::process::id()));
    let cache = leash::hub::cache();
    let wanted = |name: &str| only.is_empty() || only.iter().any(|o| o == name);

    // A recording to hear, and a model to check what was said: the
    // smallest of each, played first if any model needs them.
    let mut memo: Option<String> = None;
    let heard = |dir: &Path, recording: &str| -> Result<String, String> {
        play(
            dir,
            &program(Kind::SpeechToText, "hub::speech_to_text::whisper_tiny"),
            json!({ "memo": recording }),
        )
    };

    let mut failed = vec![];
    let mut lines = vec![];
    for m in MODELS.iter().filter(|m| wanted(m.name)) {
        let path = format!("hub::{}::{}", m.kind.word(), m.name);
        let dir = root.join(m.name);
        let had = cache.join(m.repo).exists();
        let began = Instant::now();
        let result = match m.kind {
            Kind::Text => play(&dir, &program(m.kind, &path), json!({ "name": "Ana" })),
            Kind::SpeechToText => {
                if memo.is_none() {
                    memo = Some(
                        play(
                            &root.join("memo"),
                            &program(Kind::TextToSpeech, "hub::text_to_speech::tiny_voca"),
                            json!({ "line": LINE }),
                        )
                        .expect("a recording to hear"),
                    );
                }
                play(
                    &dir,
                    &program(m.kind, &path),
                    json!({ "memo": memo.clone().unwrap() }),
                )
            }
            // What was said is heard back: a file that holds no speech is
            // not a recording of the line.
            Kind::TextToSpeech => play(&dir, &program(m.kind, &path), json!({ "line": LINE }))
                .and_then(|file| {
                    let said = heard(&root.join("heard"), &file)
                        .map_err(|why| format!("said {file}, which was not heard back: {why}"))?;
                    Ok(format!("{file} (heard back: {said})"))
                }),
            Kind::Embedding => meant(&dir, &path),
            // A picture of a few bytes is not one.
            Kind::TextToImage => play(&dir, &program(m.kind, &path), json!({ "line": "" }))
                .and_then(|file| {
                    let size = std::fs::metadata(&file).map(|f| f.len()).unwrap_or(0);
                    if size < 10_000 {
                        return Err(format!("{file} is {size} bytes"));
                    }
                    Ok(format!("{file} ({} KB)", size / 1000))
                }),
        };
        let took = began.elapsed().as_secs();
        let line = match &result {
            Ok(what) => format!("ok\t{path}\t{took} s\t{}", what.replace('\n', " ")),
            Err(why) => format!("FAILED\t{path}\t{took} s\t{why}"),
        };
        eprintln!("{line}");
        if let Some(file) = &report {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(file)
                .unwrap();
            let _ = writeln!(f, "{}", line.replace('\n', " "));
        }
        if result.is_err() {
            failed.push(m.name);
        }
        lines.push(line);
        if clean && !had {
            let _ = std::fs::remove_dir_all(cache.join(m.repo));
        }
    }
    assert!(
        !lines.is_empty(),
        "no model of the catalogue is named {only:?}"
    );
    assert!(failed.is_empty(), "these did not run: {failed:?}");
}
