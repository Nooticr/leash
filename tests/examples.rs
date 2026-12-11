//! `cargo test` plays the example program's own `test` blocks, so a change to
//! the engine that breaks what the language promises fails here.

#[test]
fn the_example_program_passes_its_own_tests() {
    let program =
        spina::Program::load("examples/outreach").unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
        spina::Program::load("examples/company").unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
        spina::Program::load("examples/hello").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in program.test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}
