//! The published catalogue of workflow patterns (workflowpatterns.com), 1 to
//! 43, and the patterns agents are put together in: each is a workflow of
//! `examples/patterns/`, named by its numbers, with a test beside it. Here they
//! are played, and none of the catalogue may go missing.

use leash::Program;
use std::collections::BTreeSet;

fn program() -> Program {
    Program::load("examples/patterns").unwrap_or_else(|e| panic!("{}", e.join("\n")))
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
    let p = program();
    for w in &p.file.workflows {
        let tested = p.file.tests.iter().any(|t| t.workflow == w.name);
        // `look`, `letter`: what a pattern begins or runs is played there.
        let begun = numbers(&w.name).is_empty();
        assert!(tested || begun, "{} has no test", w.name);
        for n in numbers(&w.name) {
            // One that is asked two ways (15) has a workflow for each.
            there.insert(n);
        }
    }
    assert_eq!(there, (1..=43).collect(), "a pattern is missing");
}

#[test]
fn every_pattern_does_what_it_says() {
    let played = program().test();
    for r in &played {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
    assert!(played.len() >= 53, "only {} were played", played.len());
}

/// The book has a row for each, and counts them right: so many as described,
/// one in part, so many another way.
#[test]
fn the_book_names_every_pattern() {
    let page = std::fs::read_to_string("docs/src/appendix-07-patterns.md").unwrap();
    let flat = page.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut fits = std::collections::BTreeMap::new();
    for n in 1..=43 {
        let row = page
            .lines()
            .find(|l| l.starts_with(&format!("| {n} |")))
            .unwrap_or_else(|| panic!("no row for pattern {n}"));
        let cells: Vec<&str> = row.split('|').map(str::trim).collect();
        assert_eq!(cells.len(), 6, "{row}");
        *fits.entry(cells[3].to_string()).or_insert(0) += 1;
    }
    assert_eq!(fits.len(), 3, "each is one of three: {fits:?}");
    assert_eq!(fits["in part"], 1, "{fits:?}");
    for (how, said) in [
        ("yes", "{} of the forty-three are called *yes*"),
        ("in part", "one *in part*"),
        ("another way", "and {} *another way*"),
    ] {
        let said = said.replace("{}", &fits[how].to_string());
        assert!(flat.contains(&said), "the page does not say: {said}");
    }
}
