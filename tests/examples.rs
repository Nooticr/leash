//! `cargo test` plays the example program's own `test` blocks, so a change to
//! the engine that breaks what the language promises fails here.

#[test]
fn the_example_program_passes_its_own_tests() {
    let program = aether::Program::load("examples/prospection")
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert!(reports.len() >= 6, "the example lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}
