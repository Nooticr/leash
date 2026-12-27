//! `--model`: every agent of a program that asks a provider's model put on one
//! model instead, for the length of a command. `leash eval --model` compares
//! models; `leash serve --model` and `leash run --model` play a program on a
//! model of this machine, or behind an address of this network, without
//! changing a line of it: a rehearsal with no paid key, a smoke run of the
//! whole stack, a machine with no way out.
//!
//! What it takes:
//!
//! - a model of the hub, as an agent writes it (`hub::text::qwen3_1_7b`,
//!   `hub::text("owner/name", "Q4_K_M")`): served by the engine on this
//!   machine, as `provider: local`;
//! - an address (`http://127.0.0.1:8080/v1`): any server that speaks
//!   OpenAI's chat completions (llama.cpp's, vLLM, Ollama, a stand-in), as
//!   `provider: openai` with that `url` and no key;
//! - any other word: the model's name, the provider kept (`claude-haiku-5-5`).
//!
//! Only the agents that ask a provider's model (`anthropic`, `openai`) move.
//! An `http` or `remote` agent is someone else's, a `local` one is on this
//! machine already, and a model that hears, speaks or draws does another job.

use crate::ast::AgentDecl;
use crate::Program;

/// Puts every agent that asks a provider's model on `spec`. Answers what the
/// caller should be told (each in a line), or why `spec` is not a model.
pub fn put_on(program: &mut Program, spec: &str) -> Result<Vec<String>, String> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err(
            "--model takes a model: a name, `hub::text::...`, or an address (http://...)".into(),
        );
    }
    let target = Target::of(spec)?;
    // The price goes with the model: an agent put on another model is priced
    // as an agent of the program that is on that model already, and is not
    // priced at all where none is (its old price would count the new model's
    // tokens at the old model's rates).
    let priced = match &target {
        Target::Name(m) => program
            .file
            .agents
            .iter()
            .find(|a| &a.model == m && a.price.is_some())
            .map(|a| (a.price.clone(), a.cached_price, a.search_price)),
        _ => None,
    };
    let mut moved = 0;
    let mut unpriced = vec![];
    for a in &mut std::sync::Arc::make_mut(&mut program.file).agents {
        if !matches!(a.provider.as_str(), "anthropic" | "openai") || a.does.is_some() {
            continue;
        }
        if matches!(&target, Target::Name(m) if &a.model == m) {
            continue;
        }
        target.apply(a);
        // The command says the model, for every tenant.
        a.choices = None;
        moved += 1;
        match &priced {
            Some((p, c, s)) => {
                a.price = p.clone();
                a.cached_price = *c;
                a.search_price = *s;
            }
            None => {
                // A model of this machine costs nothing; any other is said.
                if a.price.take().is_some() && matches!(target, Target::Name(_)) {
                    unpriced.push(format!("`{}`", a.name));
                }
                a.cached_price = None;
                a.search_price = None;
            }
        }
    }
    program.on_model = Some(spec.to_string());
    let mut said = vec![];
    if moved == 0 {
        said.push(format!(
            "--model {spec}: no agent of the program asks a provider's model (anthropic, openai): nothing moved"
        ));
    } else {
        said.push(format!(
            "--model {spec}: {moved} agent(s) on {}",
            target.words()
        ));
    }
    if !unpriced.is_empty() {
        said.push(format!(
            "--model {spec}: no agent of the program is on it with a `price`, so the money of {} is not counted",
            unpriced.join(", ")
        ));
    }
    Ok(said)
}

enum Target {
    /// A model of the hub, served on this machine.
    Hub(Box<AgentDecl>),
    /// An OpenAI-compatible server at this address.
    Url(String),
    /// Another model of the same provider.
    Name(String),
}

impl Target {
    fn of(spec: &str) -> Result<Target, String> {
        if spec.starts_with("http://") || spec.starts_with("https://") {
            return Ok(Target::Url(spec.trim_end_matches('/').to_string()));
        }
        if spec.starts_with("hub::") || spec.starts_with("huggingface") {
            // Read as an agent would write it, so that it means here exactly
            // what it means in a program, and is refused in the same words.
            let src = format!("agent on_model {{ provider: local  model: {spec} }}\n");
            let file = crate::parser::parse_file(&src)
                .map_err(|e| format!("--model {spec}: {}", e.trim_start_matches("line 1: ")))?;
            let a = file
                .agents
                .into_iter()
                .next()
                .ok_or_else(|| format!("--model {spec}: not a model"))?;
            if a.does.is_some_and(|k| k != crate::catalogue::Kind::Text) {
                return Err(format!(
                    "--model {spec}: a model that does not answer in words cannot stand for the program's agents (`hub::text::...`)"
                ));
            }
            return Ok(Target::Hub(Box::new(a)));
        }
        Ok(Target::Name(spec.to_string()))
    }

    fn apply(&self, a: &mut AgentDecl) {
        match self {
            Target::Name(m) => {
                a.model = m.clone();
                a.model_ref = None;
                a.model_var = None;
            }
            Target::Url(url) => {
                a.provider = "openai".into();
                // The server answers with the model it holds, whatever it is
                // called; the program's name for it meant another provider.
                a.model = "default".into();
                a.model_ref = None;
                a.url = Some(url.clone());
                a.url_var = None;
                (a.key, a.door) = (None, None);
                a.source = None;
                // A level of thinking is a hosted model's setting.
                a.thinking = None;
            }
            Target::Hub(m) => {
                a.provider = "local".into();
                a.model = m.model.clone();
                a.model_ref = None;
                a.source = m.source.clone();
                a.with = m.with.clone();
                a.served = m.served.clone();
                a.serve = None;
                a.port = None;
                a.url = None;
                a.url_var = None;
                (a.key, a.door) = (None, None);
                // A small model on a machine's cores thinks for minutes
                // before a line of the answer (see `openai_json`).
                a.thinking = Some("off".into());
            }
        }
    }

    fn words(&self) -> String {
        match self {
            Target::Hub(a) => format!(
                "the model of this machine {}",
                a.source
                    .as_ref()
                    .map(|(r, f)| format!("{r} ({f})"))
                    .unwrap_or_else(|| a.model.clone())
            ),
            Target::Url(u) => format!("the server at {u}"),
            Target::Name(m) => format!("`{m}`"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"
agent big { provider: anthropic  model: "claude-a"  key: ANTHROPIC_API_KEY  thinking: high
  price { input: "2.00" output: "10.00" currency: USD } }
agent small from big { model: "claude-b"  price { input: "0.10" output: "0.50" currency: USD } }
agent judge { provider: http  url: "http://127.0.0.1:9/judge" }

task t() -> x: Text {
  by: big
  goal: "say hi"
  ensure x.words >= 1 else "a word"
}
task u() -> x: Text {
  by: small
  goal: "say hi"
  ensure x.words >= 1 else "a word"
}
task v() -> x: Text {
  by: judge
  goal: "say hi"
  ensure x.words >= 1 else "a word"
}

workflow main() -> Text {
  run t() -> x
  run u() -> y
  run v() -> z
  return x
}
"#;

    fn program() -> Program {
        Program::parse(SRC).unwrap_or_else(|e| panic!("{e:?}"))
    }

    fn agent<'a>(p: &'a Program, name: &str) -> &'a AgentDecl {
        p.file.agents.iter().find(|a| a.name == name).unwrap()
    }

    #[test]
    fn a_model_of_the_hub_puts_every_provider_agent_on_this_machine() {
        let mut p = program();
        let said = put_on(&mut p, "hub::text(\"unsloth/Qwen3.5-2B-GGUF\", \"Q8_0\")").unwrap();
        assert!(said[0].contains("2 agent(s)"), "{said:?}");
        for name in ["big", "small"] {
            let a = agent(&p, name);
            assert_eq!(a.provider, "local");
            assert_eq!(
                a.source,
                Some(("unsloth/Qwen3.5-2B-GGUF".into(), "Q8_0".into()))
            );
            assert_eq!(a.key, None, "a model of this machine needs no key");
            assert_eq!(a.price, None, "nor is it priced");
            assert_eq!(a.thinking.as_deref(), Some("off"));
        }
        // Someone else's agent stays theirs.
        assert_eq!(agent(&p, "judge").provider, "http");
        // The key the program named is no longer needed to start it.
        assert!(
            p.missing_keys().is_none() || !p.missing_keys().unwrap().contains("ANTHROPIC_API_KEY")
        );
    }

    #[test]
    fn a_model_of_the_catalogue_is_read_as_a_program_writes_it() {
        let mut p = program();
        put_on(&mut p, "hub::text::qwen3_0_6b").unwrap();
        assert_eq!(agent(&p, "big").provider, "local");
        assert!(agent(&p, "big").source.is_some());
        let e = put_on(&mut program(), "hub::text::no_such_model").unwrap_err();
        assert!(
            e.contains("qwen3_0_6b"),
            "the refusal lists what there is: {e}"
        );
    }

    #[test]
    fn an_address_is_an_openai_compatible_server_with_no_key() {
        let mut p = program();
        put_on(&mut p, "http://127.0.0.1:18301/v1/").unwrap();
        let a = agent(&p, "small");
        assert_eq!(a.provider, "openai");
        assert_eq!(a.url.as_deref(), Some("http://127.0.0.1:18301/v1"));
        assert_eq!(a.key, None);
        assert_eq!(a.thinking, None);
    }

    #[test]
    fn a_name_keeps_the_provider_and_takes_the_price_of_an_agent_on_it() {
        let mut p = program();
        put_on(&mut p, "claude-b").unwrap();
        let a = agent(&p, "big");
        assert_eq!(
            (a.provider.as_str(), a.model.as_str()),
            ("anthropic", "claude-b")
        );
        assert_eq!(a.price, agent(&p, "small").price);
        let mut p = program();
        let said = put_on(&mut p, "claude-z").unwrap();
        assert!(said.iter().any(|l| l.contains("not counted")), "{said:?}");
    }
}
