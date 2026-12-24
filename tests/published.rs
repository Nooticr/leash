//! Workflows that other projects publish, written in Leash by readers who had only the
//! book and the compiler (`compare/published`). They stand as their readers left them, so
//! that what the language could once say it goes on saying.

use leash::Program;

fn folders(round: &str) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(format!("compare/published/{round}"))
        .unwrap()
        .map(|e| e.unwrap().path().display().to_string())
        .collect();
    found.sort();
    found
}

fn plays(round: &str, programs: usize, tests: usize) {
    let folders = folders(round);
    assert_eq!(folders.len(), programs);
    let mut played = 0;
    for folder in &folders {
        let program =
            Program::load(folder).unwrap_or_else(|e| panic!("{folder}:\n{}", e.join("\n")));
        for r in program.test() {
            played += 1;
            assert!(
                r.failures.is_empty(),
                "{folder}, test \"{}\":\n{}",
                r.name,
                r.failures.join("\n")
            );
        }
    }
    assert_eq!(played, tests);
}

#[test]
fn the_first_readers_programs_still_pass() {
    plays("first", 24, 139);
}

#[test]
fn the_second_readers_programs_still_pass() {
    plays("second", 10, 62);
}

#[test]
fn the_third_readers_programs_still_pass() {
    plays("third", 8, 54);
}

#[test]
fn the_fourth_readers_programs_still_pass() {
    plays("fourth", 20, 152);
}

#[test]
fn the_fifth_readers_programs_still_pass() {
    plays("fifth", 20, 167);
}

#[test]
fn the_sixth_readers_programs_still_pass() {
    plays("sixth", 16, 118);
}

#[test]
fn the_seventh_readers_programs_still_pass() {
    plays("seventh", 16, 102);
}

#[test]
fn the_eighth_readers_programs_still_pass() {
    plays("eighth", 16, 115);
}

#[test]
fn the_ninth_readers_programs_still_pass() {
    plays("ninth", 16, 99);
}

#[test]
fn the_tenth_readers_programs_still_pass() {
    plays("tenth", 12, 76);
}

#[test]
fn the_twelfth_readers_programs_still_pass() {
    plays("twelfth", 12, 99);
}

/// The page names each program that stands beside it, and no other.
#[test]
fn the_page_lists_them_all() {
    let page = std::fs::read_to_string("compare/published/README.md").unwrap();
    for round in [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth", "twelfth",
    ] {
        for folder in folders(round) {
            let name = folder.trim_start_matches("compare/published/").to_string();
            assert!(page.contains(&format!("]({name}/main.leash)")), "{name}");
        }
    }
}
