//! `cargo test` plays the example program's own `test` blocks, so a change to
//! the engine that breaks what the language promises fails here.

#[test]
fn the_example_program_passes_its_own_tests() {
    let program =
        leash::Program::load("examples/outreach").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert!(reports.len() >= 7, "the example lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn the_team_example_passes_its_own_tests() {
    let program =
        leash::Program::load("examples/company").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert!(reports.len() >= 7, "the example lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn the_hello_example_passes_its_own_tests() {
    let program =
        leash::Program::load("examples/hello").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in program.test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn the_welcome_example_passes_its_own_test() {
    let program =
        leash::Program::load("examples/welcome").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 1, "the README shows one test");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// The README's snippets are lines of this program: if it stops compiling,
/// the README is showing something the language refuses.
#[test]
fn the_tour_the_readme_quotes_still_compiles() {
    leash::Program::load("examples/tour").unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

/// Its `tools.lock` is committed: without it, `tools verified only` refuses
/// the program.
#[test]
fn the_verified_tools_example_passes_its_own_test() {
    let program =
        leash::Program::load("examples/verified").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(program.file.verified_only());
    let reports = program.test();
    assert_eq!(reports.len(), 1);
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// The workflow written for the smallest models, played with no model.
#[test]
fn the_small_model_example_passes_its_own_test() {
    let program =
        leash::Program::load("examples/small").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 1);
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// Files, a program of the machine and a model from the hub, played with
/// no model, no disk and no network: the test says what each answers.
#[test]
fn the_machine_example_passes_its_own_test() {
    let program =
        leash::Program::load("examples/machine").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in program.test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
    assert!(!std::path::Path::new("examples/machine/notes").exists());
}

/// The program at the top of the README: its test needs no model and no
/// network.
#[test]
fn the_start_example_passes_its_own_test() {
    let program =
        leash::Program::load("examples/start").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 1);
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// Several agents, each given its inputs, each with its own `on fail`.
#[test]
fn the_agents_example_passes_its_own_tests() {
    let program =
        leash::Program::load("examples/agents").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 4, "the example lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn the_desk_that_sorts_passes_its_own_tests() {
    let program =
        leash::Program::load("examples/triage").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 4, "examples/triage lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn the_refund_rules_pass_their_own_tests() {
    let program = leash::Program::load("examples/refund-rules")
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 10, "examples/refund-rules lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn the_client_rules_pass_their_own_tests() {
    let program = leash::Program::load("examples/client-rules")
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 5, "examples/client-rules lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn the_outline_passes_its_own_tests() {
    let program =
        leash::Program::load("examples/outline").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 3, "examples/outline lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn the_two_sides_of_a_door_pass_their_own_tests() {
    for (dir, tests) in [("examples/sdr", 2), ("examples/handoff", 2)] {
        let program = leash::Program::load(dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let reports = program.test();
        assert_eq!(reports.len(), tests, "{dir} lost tests");
        for r in reports {
            assert!(
                r.failures.is_empty(),
                "{dir}, test \"{}\":\n{}",
                r.name,
                r.failures.join("\n")
            );
        }
    }
    // What the server would hand a caller of /sdr.
    let program = leash::Program::load("examples/sdr").unwrap();
    let (wf, e, rest) = leash::endpoint::find(&program.file, "/sdr/runs/x").unwrap();
    assert_eq!((wf.name.as_str(), rest), ("main", vec!["runs", "x"]));
    let card = leash::endpoint::card(&program.file, wf, e, &program.plan);
    assert_eq!(card["auth"], "bearer");
    assert_eq!(card["input"]["required"], serde_json::json!(["goal"]));
    assert_eq!(
        card["output"]["properties"]["lead"]["properties"]["fit"]["enum"],
        serde_json::json!(["strong", "weak"])
    );
}

#[test]
fn the_brief_example_passes_its_own_tests() {
    let program =
        leash::Program::load("examples/brief").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 2, "the example lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// A Brainfuck interpreter and a machine of counters, written in the
/// language: the example that shows it computes whatever can be computed.
#[test]
fn the_universal_example_passes_its_own_tests() {
    let program =
        leash::Program::load("examples/universal").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 3, "the example lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// One task or one workflow per file, reached by the file's path alone
/// (`tasks::classify` for `tasks::classify::classify`), the long path still
/// working, and the short one never hiding a declaration of its own.
#[test]
fn the_modules_example_reaches_one_declaration_per_file_by_its_path() {
    let program =
        leash::Program::load("examples/modules").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 2);
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
    // From outside the program too (`leash run`, `leash plan`, POST /runs):
    // the file's path names its one workflow, and the long name still does.
    for name in [
        "workflows::refund_desk",
        "workflows::refund_desk::refund_desk",
    ] {
        let wf = program
            .workflow(Some(name))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(wf.name, "workflows::refund_desk::refund_desk");
    }
    assert!(program.workflow(Some("workflows::nothing")).is_err());
    // The long path still works.
    let dir = std::env::temp_dir().join(format!("leash-modules-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("tasks")).unwrap();
    std::fs::write(
        dir.join("tasks/greet.leash"),
        "public task greet(name: Text) -> note: Text {\n  goal: \"Greet {name}\"\n  ensure note.contains(name)\n}\n",
    )
    .unwrap();
    let main = |call: &str| {
        format!(
            "use roles {{ owner }}\nagent a {{ provider: local  model: hub::text::qwen_0_5b }}\nworkflow main(name: Text) -> Text {{\n  agent: a\n  on fail {{ retry 1 then notify owner \"x\" then abort }}\n  run {call}(name) -> note\n  return note\n}}\n"
        )
    };
    for call in ["tasks::greet", "tasks::greet::greet"] {
        std::fs::write(dir.join("main.leash"), main(call)).unwrap();
        leash::Program::load(dir.to_str().unwrap())
            .unwrap_or_else(|e| panic!("{call}: {}", e.join("\n")));
    }
    // A private declaration is not reached through the short path either.
    std::fs::write(
        dir.join("tasks/greet.leash"),
        "task greet(name: Text) -> note: Text {\n  goal: \"Greet {name}\"\n  ensure note.contains(name)\n}\n",
    )
    .unwrap();
    std::fs::write(dir.join("main.leash"), main("tasks::greet")).unwrap();
    let e = leash::Program::load(dir.to_str().unwrap())
        .err()
        .expect("private is refused");
    assert!(e.join("\n").contains("private"), "{}", e.join("\n"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Buying from a shop, and paying across a border: money leaves only when
/// what must be checked was, and by whom it must be.
#[test]
fn the_examples_that_buy_pass_their_own_tests() {
    for (name, tests) in [("shop-checkout", 3), ("cross-border", 6)] {
        let program = leash::Program::load(&format!("examples/{name}"))
            .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let reports = program.test();
        assert_eq!(reports.len(), tests, "{name} lost tests");
        for r in reports {
            assert!(
                r.failures.is_empty(),
                "{name}, test \"{}\":\n{}",
                r.name,
                r.failures.join("\n")
            );
        }
    }
}
