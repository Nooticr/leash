//! What `leash docker` writes for a program: an image that is not built
//! when the program is refused, that holds no key, and that keeps its runs
//! outside itself.

use leash::container::{container, image_name};
use leash::Program;

fn file<'a>(c: &'a leash::container::Container, name: &str) -> &'a str {
    c.files
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, text)| text.as_str())
        .unwrap_or_else(|| panic!("no {name} among the files written"))
}

#[test]
fn an_image_is_named_after_the_program_s_folder() {
    assert_eq!(image_name("welcome"), "welcome");
    assert_eq!(image_name("My Program_2"), "my-program-2");
    assert_eq!(image_name("--desk--"), "desk");
    assert_eq!(image_name("..."), "program");
}

#[test]
fn the_files_serve_the_program_and_keep_its_keys_out() {
    let program = Program::load("examples/agents").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let c = container(&program, "desk", 7700);
    let names: Vec<&str> = c.files.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, ["Dockerfile", ".dockerignore", "compose.yaml"]);

    let dockerfile = file(&c, "Dockerfile");
    // On the engine's image, whichever tag it was built under.
    assert!(dockerfile.contains("ARG LEASH_IMAGE=leash\nFROM ${LEASH_IMAGE}"));
    // A program the compiler refuses, or whose tests fail, has no image.
    assert!(dockerfile.contains("RUN leash check /app && leash test /app"));
    assert!(dockerfile.contains("VOLUME /runs"));
    assert!(dockerfile.contains("EXPOSE 7700"));
    assert!(dockerfile.contains(
        r#"CMD ["serve", "/app", "--host", "0.0.0.0", "--port", "7700", "--runs", "/runs"]"#
    ));
    // Variables are named for whoever starts the container, never given a
    // value: no `ENV KEY=...` line carries one into the image.
    for var in ["ANTHROPIC_API_KEY", "MODEL_URL"] {
        assert!(dockerfile.contains(var), "{var} is not named");
        assert!(!dockerfile.contains(&format!("ENV {var}")));
        assert!(!dockerfile.contains(&format!("{var}=")));
    }

    let ignore = file(&c, ".dockerignore");
    for kept_out in [".env", "*.jsonl", ".git/"] {
        assert!(
            ignore.lines().any(|l| l == kept_out),
            "{kept_out} is not kept out"
        );
    }

    let compose = file(&c, "compose.yaml");
    assert!(compose.contains("  desk:\n"));
    // The same name each time: a replacing container takes the runs over.
    assert!(compose.contains("hostname: desk"));
    assert!(compose.contains("init: true"));
    assert!(compose.contains("- \"7700:7700\""));
    assert!(compose.contains("- runs:/runs"));
    assert!(compose.contains("- LEASH_TOKEN"));
    assert!(compose.contains("- MODEL_URL"));
    assert!(compose.contains("- ANTHROPIC_API_KEY"));
    assert!(!compose.contains("ANTHROPIC_API_KEY="));
}

#[test]
fn another_name_and_port_are_written_everywhere() {
    let program = Program::load("examples/hello").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let c = container(&program, "greeter", 8080);
    assert!(file(&c, "Dockerfile").contains("EXPOSE 8080"));
    assert!(file(&c, "Dockerfile").contains(r#""--port", "8080""#));
    let compose = file(&c, "compose.yaml");
    assert!(compose.contains("  greeter:\n"));
    assert!(compose.contains("image: greeter"));
    assert!(compose.contains("hostname: greeter"));
    assert!(compose.contains("- \"8080:8080\""));
    // A program that names no model on this machine is given no place for one.
    assert!(!compose.contains("models"));
    assert!(!file(&c, "Dockerfile").contains("LEASH_MODELS"));
}

#[test]
fn what_would_not_work_in_a_container_is_said() {
    // An address on this machine is the container itself, once inside one.
    let small = Program::load("examples/small").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let c = container(&small, "small", 7700);
    assert!(
        c.notes
            .iter()
            .any(|n| n.contains("agent `small`") && n.contains("127.0.0.1")),
        "{:?}",
        c.notes
    );

    // An address in a variable raises no such note.
    let desk = Program::load("examples/agents").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let c = container(&desk, "desk", 7700);
    assert!(
        !c.notes.iter().any(|n| n.contains("agent `junior`")),
        "{:?}",
        c.notes
    );

    // A model run by the engine: its server is built in the container at
    // the first run, with tools the image holds, and kept with the models.
    let start = Program::load("examples/start").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let c = container(&start, "start", 7700);
    let note = c.notes.iter().find(|n| n.contains("run a model")).unwrap();
    assert!(
        note.contains("The engine builds `llama-server` (llama.cpp) for here at the first run"),
        "{note}"
    );
    assert!(!note.contains("on its PATH"), "{note}");
    let dockerfile = file(&c, "Dockerfile");
    assert!(dockerfile.contains("ENV LEASH_MODELS=/models"));
    assert!(dockerfile.contains("install -y --no-install-recommends git cmake make g++"));
    assert!(dockerfile.contains("USER leash\nENV LEASH_SERVERS=/models/servers"));
    assert!(file(&c, "compose.yaml").contains("- models:/models"));
    // A program that only writes makes no file to keep.
    assert!(!dockerfile.contains("LEASH_OUT"));
    // A program with no model of its own builds nothing.
    let hello = Program::load("examples/hello").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(!file(&container(&hello, "hello", 7700), "Dockerfile").contains("cmake"));

    // A server of the program's own choosing is the image's to hold.
    let own = Program::parse(
        r#"
agent small { provider: local model: "m.gguf" serve: "my-server {model} {port}" }
use roles { owner }
workflow main() -> Text {
  agent: small
  on fail { retry 0 then notify owner "x" then abort }
  task t -> note: Text { goal: "g" ensure note.exists }
  ensure note.exists
  return note
}"#,
    )
    .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let c = container(&own, "own", 7700);
    let note = c.notes.iter().find(|n| n.contains("run a model")).unwrap();
    assert!(
        note.contains("The image needs `my-server` for small on its PATH"),
        "{note}"
    );
    assert!(!file(&c, "Dockerfile").contains("cmake"));

    // Each kind of model has its own server, and what the models say aloud
    // and draw is kept in a volume of its own.
    let studio = Program::load("examples/studio").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let c = container(&studio, "studio", 7700);
    let note = c.notes.iter().find(|n| n.contains("run a model")).unwrap();
    assert!(
        note.contains("`whisper-server` (whisper.cpp) for ear"),
        "{note}"
    );
    assert!(
        note.contains("`llama-server` (llama.cpp) for writer, voice"),
        "{note}"
    );
    assert!(
        note.contains("`sd-server` (stable-diffusion.cpp) for brush"),
        "{note}"
    );
    assert!(file(&c, "Dockerfile").contains("(whisper-server, llama-server, sd-server)"));
    assert!(file(&c, "Dockerfile").contains("ENV LEASH_OUT=/out"));
    assert!(file(&c, "compose.yaml").contains("- out:/out"));
    assert!(file(&c, "compose.yaml").contains("  out:\n"));
    assert!(file(&c, ".dockerignore").contains("out/"));
}
