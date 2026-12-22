//! The published catalogue of workflow patterns (workflowpatterns.com), 1 to
//! 43, and the patterns agents are put together in: each is a workflow of
//! `examples/patterns/`, named by its numbers, with a test beside it. Here they
//! are played, and none of the catalogue may go missing.

use leash::Program;
use std::collections::BTreeSet;

fn programs() -> Vec<Program> {
    let mut paths: Vec<_> = std::fs::read_dir("examples/patterns")
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "leash"))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|p| Program::load(p.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n"))))
        .collect()
}

/// `p02_p03_split_and_synchronize`: 2 and 3.
fn numbers(workflow: &str) -> Vec<u32> {
    workflow
        .split('_')
        .map_while(|w| w.strip_prefix('p')?.parse().ok())
        .collect()
}

#[test]
fn every_pattern_of_the_catalogue_is_written_and_tested() {
    let mut there = BTreeSet::new();
    for p in programs() {
        for w in &p.file.workflows {
            let tested = p.file.tests.iter().any(|t| t.workflow == w.name);
            // `look`, `letter`: what a pattern begins or runs is played there.
            let begun = numbers(&w.name).is_empty();
            assert!(tested || begun, "{} has no test", w.name);
            for n in numbers(&w.name) {
                assert!(there.insert(n), "pattern {n} is there twice");
            }
        }
    }
    assert_eq!(there, (1..=43).collect(), "a pattern is missing");
}

#[test]
fn every_pattern_does_what_it_says() {
    let mut played = 0;
    for p in programs() {
        for r in p.test() {
            assert!(
                r.failures.is_empty(),
                "{}, test \"{}\":\n{}",
                p.files[0],
                r.name,
                r.failures.join("\n")
            );
            played += 1;
        }
    }
    assert!(played >= 53, "only {played} tests were played");
}

/// The page of the book says where each pattern is: a row for each number.
#[test]
fn the_book_names_every_pattern() {
    let page = std::fs::read_to_string("docs/src/ch16-08-patterns.md").unwrap();
    for n in 1..=43 {
        let row = page
            .lines()
            .find(|l| l.starts_with(&format!("| {n} |")))
            .unwrap_or_else(|| panic!("no row for pattern {n}"));
        assert_eq!(row.matches('|').count(), 5, "{row}");
    }
}
