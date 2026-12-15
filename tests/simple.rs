//! A program says each thing once. An agent that is another with one
//! setting changed is one line (`agent b from a { ... }`); an eval that is
//! another with one agent changed is one line too (`eval "..." = desk(b)`);
//! and what the compiler refuses says what to write instead.

use leash::ast::{AgentDecl, EvalDecl};
use leash::Program;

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

/// An agent as the engine reads it, without where or how it was written.
fn bare(a: &AgentDecl) -> String {
    let mut a = a.clone();
    a.line = 0;
    a.base = None;
    a.set = vec![];
    a.inherited = 0;
    if let Some(f) = a.on_fail.as_mut() {
        f.1 = 0;
    }
    format!("{a:?}")
}

fn agent<'p>(p: &'p Program, name: &str) -> &'p AgentDecl {
    p.file
        .agent(name)
        .unwrap_or_else(|| panic!("no agent `{name}`"))
}

fn eval_bare(e: &EvalDecl) -> String {
    let scores: Vec<String> = e
        .scores
        .iter()
        .map(|s| format!("{} {:?} {:?}", s.name, s.cond, s.at_least))
        .collect();
    format!(
        "{} {} {:?} {} {:?} {} {:?} {scores:?}",
        e.name, e.workflow, e.args, e.role, e.cases, e.times, e.answers
    )
}

const BASE: &str = r#"
agent small {
  provider:   local
  model:      hub::text::qwen3_1_7b
  thinking:   off
  max_tokens: 1200
  system:     "You work on a desk."
  on fail {
    retry 2
    notify owner "Not handled"
    abort
  }
}
use roles { owner }
workflow main(brain: Agent = small, q: Text = "hi") -> Text {
  agent: brain
  let a = task "Say {q}"
  return a
}
"#;

#[test]
fn an_agent_that_starts_from_another_says_only_what_differs() {
    let short = format!(
        r#"{BASE}
agent big from small {{ model: hub::text("unsloth/Qwen3.5-2B-GGUF", "Q8_0") }}
agent haiku from small {{
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
  max_tokens: 3000
  price {{ input: "0.10" output: "0.50" currency: USD }}
}}
"#
    );
    let long = format!(
        r#"{BASE}
agent big {{
  provider:   local
  model:      hub::text("unsloth/Qwen3.5-2B-GGUF", "Q8_0")
  thinking:   off
  max_tokens: 1200
  system:     "You work on a desk."
  on fail {{ retry 2  notify owner "Not handled"  abort }}
}}
agent haiku {{
  provider:   anthropic
  model:      "claude-haiku-5-5"
  key:        ANTHROPIC_API_KEY
  thinking:   off
  max_tokens: 3000
  system:     "You work on a desk."
  price {{ input: "0.10" output: "0.50" currency: USD }}
  on fail {{ retry 2  notify owner "Not handled"  abort }}
}}
"#
    );
    let (s, l) = (accepted(&short), accepted(&long));
    for name in ["big", "haiku", "small"] {
        assert_eq!(
            bare(agent(&s, name)),
            bare(agent(&l, name)),
            "agent `{name}`"
        );
    }
    // The model of the hub is the child's whole: its file and its source,
    // never the base's file with the child's source.
    let big = agent(&s, "big");
    assert_eq!(big.source.as_ref().unwrap().0, "unsloth/Qwen3.5-2B-GGUF");
    assert_eq!(big.model, "Q8_0");
    assert_eq!(agent(&s, "haiku").source, None);
}

#[test]
fn what_an_agent_writes_for_itself_replaces_its_bases_whole() {
    // `on fail` and `price` are blocks: written, they are the agent's own.
    let p = accepted(&format!(
        r#"{BASE}
agent careful from small {{
  on fail {{ retry 5  notify owner "Careful: not handled"  abort }}
}}
"#
    ));
    let (small, careful) = (agent(&p, "small"), agent(&p, "careful"));
    assert_eq!(small.on_fail.as_ref().unwrap().0.len(), 3);
    assert_ne!(
        format!("{:?}", small.on_fail.as_ref().unwrap().0),
        format!("{:?}", careful.on_fail.as_ref().unwrap().0)
    );
    assert_eq!(careful.thinking.as_deref(), Some("off"));
    assert_eq!(careful.model, small.model);
    assert_eq!(careful.source, small.source);
}

#[test]
fn none_leaves_a_setting_unsaid_whatever_the_base_says() {
    let p = accepted(&format!(
        r#"{BASE}
agent plain from small {{ thinking: none  max_tokens: none }}
"#
    ));
    let plain = agent(&p, "plain");
    assert_eq!((plain.thinking.clone(), plain.max_tokens), (None, None));
    assert_eq!(agent(&p, "small").thinking.as_deref(), Some("off"));
    assert_eq!(plain.system, agent(&p, "small").system);
}

#[test]
fn a_chain_of_agents_is_read_from_its_root_in_any_order() {
    // The grandchild is written first.
    let p = accepted(&format!(
        r#"{BASE}
agent third from second {{ max_tokens: 50 }}
agent second from first {{ thinking: low }}
agent first from small {{ system: "First." }}
"#
    ));
    let third = agent(&p, "third");
    assert_eq!(third.max_tokens, Some(50));
    assert_eq!(third.thinking.as_deref(), Some("low"));
    assert_eq!(third.system.as_deref(), Some("First."));
    assert_eq!(third.provider, "local");
    assert_eq!(third.base.as_ref().unwrap().0, "second");
}

#[test]
fn an_agent_keeps_the_inputs_of_its_base_and_may_add_its_own() {
    let p = accepted(
        r#"
agent writer(company: Text, tone: Text = "plain") {
  provider: anthropic
  model:    "claude-opus-5-5"
  key:      K
  system:   "You write for {company}. Your tone is {tone}."
  on fail { retry 1  notify owner "No note for {company}"  abort }
}
agent poet(effort: Text = "high") from writer {
  thinking: effort
}
use roles { owner }
workflow main(company: Text) -> Text {
  agent: poet(company, tone: "warm", effort: "low")
  return task "A line"
}
test "the base's inputs are read in the child" {
  run main(company: "Atelier") as owner
  task answer returns "Hello"
  expect done
}
"#,
    );
    let poet = agent(&p, "poet");
    let names: Vec<&str> = poet.params.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["company", "tone", "effort"]);
    assert_eq!(poet.given, [("thinking".to_string(), "effort".to_string())]);
    assert!(
        poet.system_parts.is_some(),
        "the system text reads the inputs"
    );
    for r in p.test() {
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
}

#[test]
fn an_agent_that_starts_from_nothing_is_refused_with_the_nearest_name() {
    refused(
        &format!("{BASE}\nagent big from smal {{ max_tokens: 5 }}\n"),
        "agent `big` starts from `smal`, and there is no agent of that name (did you mean `small`?)",
    );
    refused(
        &format!(
            "{BASE}\nagent a from b {{ max_tokens: 5 }}\nagent b from a {{ max_tokens: 6 }}\n"
        ),
        "which starts from",
    );
    refused(
        &format!("{BASE}\nagent a from a {{ max_tokens: 5 }}\n"),
        "starts from `a`, which starts from `a` again",
    );
    // A base's provider is the child's, so a child with none still needs one.
    refused(
        "agent a { model: \"m\" }\nagent b from a { max_tokens: 5 }\nmain() { return task \"x\" }",
        "needs a `provider`",
    );
}

const DESK: &str = r#"
agent small { provider: local  model: hub::text::qwen3_1_7b }
agent big { provider: local  model: hub::text::qwen_3b }
use roles { owner }
workflow main(brain: Agent = small, q: Text = "hi") -> Text {
  agent: brain
  on fail { notify owner "x"  abort }
  return task "Say {q}"
}
"#;

#[test]
fn an_eval_made_of_a_template_is_the_eval_written_out() {
    let short = format!(
        r#"{DESK}
eval desk(brain: Agent, emails: Text = "evals/a.json", rounds: Int = 2) {{
  cases from emails
  run main(q: case.q, brain: brain) as owner
  times rounds
  score "says it": result.contains(case.q) at least 90%
  score "short": case.n.all(n => n > 0 && result.len < 100)
}}
eval "on big" = desk(big)
eval "on small, more, elsewhere" = desk(small, "evals/b.json", rounds: 4)
eval "named" = desk(brain: big, emails: "evals/c.json")
"#
    );
    let long = format!(
        r#"{DESK}
eval "on big" {{
  cases from "evals/a.json"
  run main(q: case.q, brain: big) as owner
  times 2
  score "says it": result.contains(case.q) at least 90%
  score "short": case.n.all(n => n > 0 && result.len < 100)
}}
eval "on small, more, elsewhere" {{
  cases from "evals/b.json"
  run main(q: case.q, brain: small) as owner
  times 4
  score "says it": result.contains(case.q) at least 90%
  score "short": case.n.all(n => n > 0 && result.len < 100)
}}
eval "named" {{
  cases from "evals/c.json"
  run main(q: case.q, brain: big) as owner
  times 2
  score "says it": result.contains(case.q) at least 90%
  score "short": case.n.all(n => n > 0 && result.len < 100)
}}
"#
    );
    let (s, l) = (accepted(&short), accepted(&long));
    assert_eq!(s.file.evals.len(), 3);
    for (a, b) in s.file.evals.iter().zip(&l.file.evals) {
        assert_eq!(eval_bare(a), eval_bare(b), "eval \"{}\"", a.name);
    }
}

#[test]
fn a_template_input_is_not_read_where_a_lambda_names_it_again() {
    // `n` is the lambda's own: only the free `n` is the template's.
    let p = accepted(&format!(
        r#"{DESK}
eval t(n: Int) {{
  cases [ {{ xs: [1, 2] }} ]
  run main() as owner
  score "all": case.xs.all(n => n > 0) && result.len > n
}}
eval "e" = t(3)
"#
    ));
    let sc = &p.file.evals[0].scores[0];
    let shown = format!("{:?}", sc.cond);
    assert!(shown.contains("Lit(Number(3))"), "{shown}");
    assert!(shown.contains("Lambda(\"n\""), "{shown}");
    assert_eq!(shown.matches("Var(\"n\")").count(), 1, "{shown}");
}

#[test]
fn an_eval_made_of_a_template_is_refused_for_what_is_wrong_with_it() {
    let t = format!(
        r#"{DESK}
eval desk(brain: Agent, emails: Text = "evals/a.json", rounds: Int = 2) {{
  cases from emails
  run main(q: case.q, brain: brain) as owner
  times rounds
  score "s": result.len > 0
}}
"#
    );
    refused(
        &format!("{t}eval \"x\" = dsk(big)\n"),
        "eval \"x\" is made of `dsk`, and there is no eval of that name to make it of (did you mean `desk`?)",
    );
    refused(&format!("{t}eval \"x\" = desk()\n"), "which needs `brain`");
    refused(
        &format!("{t}eval \"x\" = desk(big, emals: \"b.json\")\n"),
        "`desk` has no input `emals` (did you mean `emails`?)",
    );
    refused(
        &format!("{t}eval \"x\" = desk(big, \"b.json\", 3, 4)\n"),
        "`desk` takes (brain, emails?, rounds?; `?` has a default), and is given 4 value(s)",
    );
    refused(
        &format!("{t}eval \"x\" = desk(big, brain: small)\n"),
        "gives `brain` twice",
    );
    // A path and a count are written out, so that the file can be read
    // before anything runs.
    refused(
        &format!("{t}eval \"x\" = desk(big, case.file)\n"),
        "`cases from emails` takes the path of a file, written out",
    );
    refused(
        &format!("{t}eval \"x\" = desk(big, rounds: 0)\n"),
        "`times rounds` takes a whole number, 1 or more, written out",
    );
    // What the played eval is, is checked as any eval is.
    refused(
        &format!("{t}eval \"x\" = desk(nobody)\n"),
        "`nobody` is not known here",
    );
    refused(
        &format!("{t}eval \"x\" = desk(big)\neval \"x\" = desk(small)\n"),
        "eval \"x\" is declared twice",
    );
    refused(
        &format!(
            "{t}eval desk(brain: Agent) {{ cases [] run main() as owner score \"s\": true }}\n"
        ),
        "eval `desk` is declared twice",
    );
    refused(
        &format!("{DESK}eval t(case: Text) {{ cases [] run main() as owner score \"s\": true }}\n"),
        "`case` is what an eval reads on its own",
    );
    // An input a plain eval does not have is no input.
    refused(
        &format!(
            "{DESK}eval \"x\" {{ cases from nowhere run main() as owner score \"s\": true }}\n"
        ),
        "expected a string",
    );
}

#[test]
fn a_template_is_shared_across_the_files_of_a_program() {
    let dir = std::env::temp_dir().join(format!("leash-simple-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.leash"),
        format!("{DESK}\neval \"on big\" = desk(big)\n"),
    )
    .unwrap();
    std::fs::write(
        dir.join("shapes.leash"),
        "eval desk(brain: Agent) {\n  cases [ { q: \"hi\" } ]\n  run main(q: case.q, brain: brain) as owner\n  score \"echo\": result.len > 0\n}\n",
    )
    .unwrap();
    let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert_eq!(p.file.evals.len(), 1);
    assert_eq!(p.file.evals[0].name, "on big");
    let _ = std::fs::remove_dir_all(&dir);
}

const TYPOS: &str = r#"
agent a { provider: anthropic model: "m" key: K }
use roles { owner }
"#;

#[test]
fn a_name_that_is_nearly_one_the_language_has_says_which() {
    refused(
        "agent a { provder: anthropic model: \"m\" key: K }",
        "not `provder` (did you mean `provider`?)",
    );
    refused(
        "agent a { provider: anthropc model: \"m\" key: K }",
        "unknown provider `anthropc` (did you mean `anthropic`?)",
    );
    refused(
        "agent a { provider: anthropic model: \"m\" key: K thinking: hgh }",
        "not `hgh` (did you mean `high`?)",
    );
    refused(
        &format!(
            "{TYPOS}task t(x: Text) -> y: Text {{\n  gol: \"do {{x}}\"\n  ensure y.exists\n}}\n"
        ),
        "(did you mean `goal`?), found `gol`",
    );
    let method = |expr: &str| {
        format!("{TYPOS}workflow main(name: Text = \"a\") -> Text {{\n  agent: a\n  on fail {{ notify owner \"x\" abort }}\n  let g = task \"hi {{name}}\"\n  return {expr}\n}}\n")
    };
    refused(&method("g.to_uper()"), "(did you mean `to_upper`?)");
    refused(&method("g.contanis(\"a\")"), "(did you mean `contains`?)");
    // What other languages call a length is not guessed at by spelling.
    refused(
        &method("g.length"),
        "a Text has no `.length` (did you mean `len`?)",
    );
    refused(&method("g.lenght"), "(did you mean `len`?)");
    refused(&method("g.size"), "(did you mean `len`?)");
}

#[test]
fn a_workflow_with_no_return_type_is_told_how_to_write_one() {
    refused(
        &format!("{TYPOS}workflow main() {{\n  agent: a\n  return task \"x\"\n}}\n"),
        "workflow `main` says what it returns, between its inputs and its `{`: `workflow main(...) -> Text { ... }`",
    );
}

fn leash(dir: &std::path::Path, args: &[&str]) -> (i32, String) {
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(dir)
        .env_remove("ANTHROPIC_API_KEY")
        .args(args)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    (o.status.code().unwrap_or(-1), text)
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-simple-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A first program that asks a model passes its own test with no model and
/// no key, and says what is left to do for a real run.
#[test]
fn leash_new_can_write_a_first_agent_that_tests_with_no_key() {
    let dir = scratch("new");
    for kind in ["anthropic", "local"] {
        let (code, said) = leash(&dir, &["new", kind, "--agent", kind]);
        assert_eq!(code, 0, "{said}");
        assert!(said.contains("plays its test: no model, no key"), "{said}");
        let program = dir.join(kind);
        let (code, said) = leash(&dir, &["test", kind]);
        assert!(code == 0 && said.contains("1 test(s), 0 failed"), "{said}");
        // Nothing legal and probably not meant is left in what it writes.
        let (code, said) = leash(&dir, &["analyze", kind, "--deny", "warnings"]);
        assert!(code == 0, "{kind}: {said}");
        let ignore = std::fs::read_to_string(program.join(".gitignore")).unwrap();
        assert_eq!(ignore, ".env\n.leash/\n");
        // A second `new` on the same place is not an overwrite.
        let (code, said) = leash(&dir, &["new", kind, "--agent", kind]);
        assert!(
            code != 0 && said.contains("there is already a program here"),
            "{said}"
        );
    }
    let (code, said) = leash(&dir, &["new", "x", "--agent", "antropic"]);
    assert!(
        code != 0 && said.contains("(did you mean `anthropic`?)"),
        "{said}"
    );
    assert!(!dir.join("x").exists());
    // The hosted one says where the key goes, with the path to write it at.
    let (code, said) = leash(&dir, &["run", "anthropic"]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("agent writer needs the variable ANTHROPIC_API_KEY")
            && said.contains("echo 'ANTHROPIC_API_KEY=...' >> ")
            && said.contains(".env"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_command_line_no_command_takes_says_what_to_type_instead() {
    let dir = scratch("cli");
    let (code, said) = leash(&dir, &["chek", "."]);
    assert_eq!(code, 1);
    assert!(
        said.contains("no command `chek` (did you mean `check`?)"),
        "{said}"
    );
    // `leash check` alone is the program of this directory, as `leash run`.
    let (code, said) = leash(&dir, &["check"]);
    assert_eq!(code, 1);
    assert!(
        said.contains(".: no main.leash here, so this folder is not a program"),
        "{said}"
    );
    let (_, said) = leash(&dir, &["check", "a", "b"]);
    assert!(
        said.contains("leash check: not the arguments it takes")
            && said.contains("leash check  [program]"),
        "{said}"
    );
    // A flag nothing reads is said, with the nearest, and not played silently.
    let (_, said) = leash(&dir, &["new", "p"]);
    assert!(said.contains("created"), "{said}");
    let (code, said) = leash(&dir, &["test", "p", "--holse", "off"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains(
            "`--holse` is not a flag of any command, and is ignored (did you mean `--holes`?)"
        ),
        "{said}"
    );
    let (code, said) = leash(&dir, &["--help"]);
    assert_eq!(code, 0);
    assert!(
        said.starts_with("leash: a workflow language for agents"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A model server that is not there is said so at once, with what to do,
/// instead of being asked again for twenty seconds.
#[test]
fn a_model_server_that_is_not_listening_is_said_so_at_once() {
    let dir = scratch("down");
    // A port nothing listens on: one that was bound, and let go.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        dir.join("main.leash"),
        format!(
            "agent a {{ provider: openai  url: \"http://127.0.0.1:{port}/v1\"  model: \"m\" }}\nmain(x: Text = \"hi\") {{ return task \"Say {{x}}\" }}\n"
        ),
    )
    .unwrap();
    let began = std::time::Instant::now();
    let (code, said) = leash(&dir, &["run", "--view", "lines"]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("could not be reached") && said.contains("nothing is listening there"),
        "{said}"
    );
    assert!(began.elapsed().as_secs() < 8, "{:?}", began.elapsed());
    // The address is said once, not twice.
    assert!(!said.contains("/v1/chat/completions: http://"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The example the docs quote: three agents from one, three evals from one.
#[test]
fn the_variants_example_is_three_agents_and_three_evals_written_once() {
    let p = Program::load("examples/variants").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
    let names: Vec<&str> = p.file.evals.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["on Haiku", "on Qwen3 1.7B", "on Opus, once"]);
    assert_eq!(p.file.evals[2].times, 1);
    assert_eq!(p.file.evals[0].times, 3);
    // What `none` takes away stays taken away; what is not written is Haiku's.
    let qwen = p.file.agent("qwen").unwrap();
    assert_eq!((qwen.key.clone(), qwen.price.clone()), (None, None));
    assert_eq!(qwen.thinking.as_deref(), Some("off"));
    assert_eq!(qwen.system, p.file.agent("haiku").unwrap().system);
    assert_eq!(p.file.agent("opus").unwrap().provider, "anthropic");
}
