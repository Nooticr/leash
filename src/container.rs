//! A program as a container. `spina docker <program>` writes, beside the
//! program, what Docker needs to build an image of it and run it: the image
//! holds the engine and the program, is not built if the compiler refuses the
//! program or one of its tests fails, and serves the program's workflows.
//! What belongs to a machine (keys, addresses, the runs) is given when the
//! container starts and is never copied into the image.

use crate::Program;

/// What `spina docker` writes, and what whoever runs it should know.
pub struct Container {
    /// Each file, by its name in the program's directory.
    pub files: Vec<(&'static str, String)>,
    /// What the program asks of the machine a container cannot give by
    /// itself: said once, when the files are written.
    pub notes: Vec<String>,
}

/// A name Docker accepts for an image and a service: lower case, digits,
/// `-`; `program` if nothing is left.
pub fn image_name(dir: &str) -> String {
    let mut name = String::new();
    for c in dir.chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_matches('-').to_string();
    if name.is_empty() {
        "program".to_string()
    } else {
        name
    }
}

/// Whether an address points at the machine itself: inside a container that
/// is the container, where nothing else listens.
fn on_this_machine(url: &str) -> bool {
    ["://127.0.0.1", "://localhost", "://0.0.0.0", "://[::1]"]
        .iter()
        .any(|here| url.contains(here))
}

pub fn container(program: &Program, name: &str, port: u16) -> Container {
    let file = &program.file;
    // The variables the program names, each once, with who asks for it.
    let mut variables: Vec<(String, String)> = vec![];
    for need in program.needs() {
        match variables.iter_mut().find(|(v, _)| *v == need.var) {
            Some((_, who)) => {
                who.push_str(", ");
                who.push_str(&need.what);
            }
            None => variables.push((need.var, need.what)),
        }
    }
    let local: Vec<&str> = file
        .agents
        .iter()
        .filter(|a| a.provider == "local")
        .map(|a| a.name.as_str())
        .collect();

    let mut notes = vec![];
    for a in &file.agents {
        if let Some(url) = a.url.as_deref().filter(|u| on_this_machine(u)) {
            notes.push(format!(
                "agent `{}` is at {url}: inside a container that address is the container itself. Keep the address in a variable (`url: MODEL_URL`) and give it when the container starts.",
                a.name
            ));
        }
    }
    for e in file.tools.iter().chain(&file.handler_sets) {
        if let Some(url) = e.url.as_deref().filter(|u| on_this_machine(u)) {
            notes.push(format!(
                "`{}` is at {url}: inside a container that address is the container itself. Keep the address in a variable (`url: SERVICE_URL`) and give it when the container starts.",
                e.name
            ));
        }
        if e.cli {
            notes.push(format!(
                "`tools {}` runs programs of the machine ({}): the image holds the engine and nothing else, so add them to the Dockerfile, as root (`USER root`, `RUN apt-get update && apt-get install -y ...`, then `USER spina`).",
                e.name,
                e.names.join(", ")
            ));
        }
    }
    // The servers the engine builds itself, and those the image must hold.
    let mut builds: Vec<&'static str> = vec![];
    if !local.is_empty() {
        // Each server once, with the agents it runs for.
        let mut built: Vec<(String, Vec<&str>)> = vec![];
        let mut brought: Vec<(String, Vec<&str>)> = vec![];
        for a in file.agents.iter().filter(|a| a.provider == "local") {
            let command = crate::serve_local::command(a);
            let program = command.split_whitespace().next().unwrap_or_default();
            let (said, list) = match crate::server_build::recipe(program) {
                Some(r) => {
                    if !builds.contains(&r.program) {
                        builds.push(r.program);
                    }
                    (format!("`{}` ({})", r.program, r.project), &mut built)
                }
                None => (format!("`{program}`"), &mut brought),
            };
            match list.iter_mut().find(|(s, _)| *s == said) {
                Some((_, who)) => who.push(&a.name),
                None => list.push((said, vec![&a.name])),
            }
        }
        let each = |list: &[(String, Vec<&str>)]| -> String {
            list.iter()
                .map(|(s, who)| format!("{s} for {}", who.join(", ")))
                .collect::<Vec<_>>()
                .join("; ")
        };
        let mut note = format!(
            "agent(s) {} run a model on the machine itself.",
            local.join(", ")
        );
        if !built.is_empty() {
            note.push_str(&format!(
                " The engine builds {} at the first run in the container (a few minutes, once): the image holds git, cmake and a compiler for that, and what is built is kept with the models.",
                each(&built)
            ));
        }
        if !brought.is_empty() {
            note.push_str(&format!(
                " The image needs {} on its PATH: add it to the Dockerfile.",
                each(&brought)
            ));
        }
        note.push_str(" Models are kept in the `models` volume. To run the model elsewhere, make the agent `provider: openai` with the address of a model server in a variable.");
        notes.push(note);
    }
    if file
        .tools
        .iter()
        .any(|e| e.builtin && e.names.iter().any(|n| n == "write_file"))
    {
        notes.push(
            "the program writes files (`write_file`): they are written under /app, inside the container, and go when it does. Mount a folder there to keep them."
                .to_string(),
        );
    }
    if std::env::var("SPINA_TOKEN").map_or(true, |t| t.is_empty()) {
        notes.push(
            "the server listens beyond the container: set SPINA_TOKEN where it runs, so that every call must carry it."
                .to_string(),
        );
    }

    let listed = if variables.is_empty() {
        "#   (this program names none)\n".to_string()
    } else {
        variables
            .iter()
            .map(|(var, who)| format!("#   {var:<24} {who}\n"))
            .collect()
    };
    let passed: String = variables
        .iter()
        .map(|(var, _)| format!(" -e {var}"))
        .collect();
    let models_env = if local.is_empty() {
        ""
    } else {
        "\n# Models fetched from the hub are kept outside the image too.\nENV SPINA_MODELS=/models\nVOLUME /models\n"
    };
    let servers_env = if builds.is_empty() {
        String::new()
    } else {
        format!(
            "\n# The engine builds the server of its models ({}) at the first run, on the\n# machine that runs it, and keeps it with the models: the image holds what\n# that build needs.\nUSER root\nRUN apt-get update \\\n    && apt-get install -y --no-install-recommends git cmake make g++ \\\n    && rm -rf /var/lib/apt/lists/*\nUSER spina\nENV SPINA_SERVERS=/models/servers\n",
            builds.join(", ")
        )
    };

    // Recordings and pictures a run makes are files: kept outside the
    // image, as its runs are.
    let makes = file.agents.iter().any(|a| {
        matches!(
            a.does,
            Some(crate::catalogue::Kind::TextToSpeech | crate::catalogue::Kind::TextToImage)
        )
    });
    let out_env = if makes {
        "\n# What its models say aloud and draw is kept outside the image too.\nENV SPINA_OUT=/out\nVOLUME /out\n"
    } else {
        ""
    };

    let dockerfile = format!(
        r#"# Written by `spina docker`. An image of this program, on the engine's.
#
#   docker build -t {name} .
#   docker run --init -p {port}:{port} -v {name}-runs:/runs -e SPINA_TOKEN{passed} {name}
#
# or, with compose.yaml beside this file:   docker compose up --build
#
# The engine's image is built once, from Spina's repository:
#   docker build -t spina <the spina repository>
ARG SPINA_IMAGE=spina
FROM ${{SPINA_IMAGE}}

WORKDIR /app
COPY . /app

# The image is not built if the compiler refuses the program or one of its
# tests fails. Tests play with no model, no key and no network.
RUN spina check /app && spina test /app

# Runs live outside the image: a container that replaces another picks up
# the runs it was playing, and the questions people have yet to answer.
VOLUME /runs
{models_env}{servers_env}{out_env}
# Keys and addresses are the machine's: given when the container starts
# (`-e NAME`, or `environment:` in compose.yaml), never copied into the
# image. `.env` stays out of it (see .dockerignore).
{listed}
EXPOSE {port}
ENTRYPOINT ["spina"]
# Serves the program's workflows. One run and no server:
#   docker run --rm{passed} {name} run /app name=value
CMD ["serve", "/app", "--host", "0.0.0.0", "--port", "{port}", "--runs", "/runs"]
"#
    );

    let ignore = "# Written by `spina docker`: what stays out of the image.
# Keys and addresses are given to the container, not built into it.
.env
.env.*
!.env.example
# Runs are the machine's, in a volume; so is what they made.
*.jsonl
*.jsonl.playing
runs/
out/
.git/
target/
node_modules/
Dockerfile
compose.yaml
.dockerignore
"
    .to_string();

    let mut environment = String::from("      - SPINA_TOKEN\n");
    for (var, who) in &variables {
        environment.push_str(&format!("      - {var:<24} # {who}\n"));
    }
    let (models_mount, models_volume) = if local.is_empty() {
        ("", "")
    } else {
        ("      - models:/models\n", "  models:\n")
    };
    let (out_mount, out_volume) = if makes {
        ("      - out:/out\n", "  out:\n")
    } else {
        ("", "")
    };
    let compose = format!(
        r#"# Written by `spina docker`.   docker compose up --build
#
# The engine's image is built once, from Spina's repository:
#   docker build -t spina <the spina repository>
services:
  {name}:
    build:
      context: .
      args:
        SPINA_IMAGE: ${{SPINA_IMAGE:-spina}}
    image: {name}
    # The same name each time: a run is held by the machine that plays it,
    # and a container that replaces another then takes its runs over at once.
    hostname: {name}
    # A first process that passes signals on and collects what is left behind.
    init: true
    ports:
      - "{port}:{port}"
    # Taken from the shell that starts compose, or from the `.env` beside
    # this file if there is one. Never built into the image.
    environment:
{environment}    env_file:
      - path: .env
        required: false
    volumes:
      - runs:/runs
{models_mount}{out_mount}    restart: unless-stopped

volumes:
  runs:
{models_volume}{out_volume}"#
    );

    Container {
        files: vec![
            ("Dockerfile", dockerfile),
            (".dockerignore", ignore),
            ("compose.yaml", compose),
        ],
        notes,
    }
}
