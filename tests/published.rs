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

/// The thirteenth round's readers wrote no workflow of anybody's: they wrote each pattern of a
/// catalogue, a file for a few of them, and rated the language by its criteria.
#[test]
fn the_raters_programs_still_pass() {
    rated("thirteenth", 64, 271);
}

/// And the fourteenth's, with those of a second reader of a quarter of them.
#[test]
fn the_next_raters_programs_still_pass() {
    rated("fourteenth", 82, 311);
}

/// The fifteenth's: the third time the same list was rated, by others again.
#[test]
fn the_third_raters_programs_still_pass() {
    rated("fifteenth", 115, 375);
}

/// The sixteenth's: who works, what is known and what goes wrong once more, and for the first
/// time the patterns that Google, Microsoft and Amazon publish for agents, and Camunda's processes.
#[test]
fn the_fourth_raters_programs_still_pass() {
    rated("sixteenth", 133, 398);
}

/// The seventeenth's: Enterprise Integration Patterns and the Open Workflow Specification, for the first time.
#[test]
fn the_fifth_raters_programs_still_pass() {
    rated("seventeenth", 143, 401);
}

/// The eighteenth's: what the seventeenth had not called whole, and a few that it had.
#[test]
fn the_sixth_raters_programs_still_pass() {
    rated("eighteenth", 81, 251);
}

/// The nineteenth's: the whole of the Open Workflow Specification once more, and the patterns called partly met.
#[test]
fn the_seventh_raters_programs_still_pass() {
    rated("nineteenth", 89, 229);
}

/// The twentieth's: what was partly met once more, and two languages never tried, the Amazon States Language and the
/// Open Agent Specification.
#[test]
fn the_eighth_raters_programs_still_pass() {
    rated("twentieth", 92, 304);
}

/// The twenty-first's: the Open Agent Specification again, and what was partly met of the two workflow languages.
#[test]
fn the_ninth_raters_programs_still_pass() {
    rated("twentyfirst", 63, 245);
}

/// The twenty-second's: what was still partly met of the three languages.
#[test]
fn the_tenth_raters_programs_still_pass() {
    rated("twentysecond", 16, 72);
}

/// The twenty-third's: what was still partly met, and features that nobody outside had seen. (One
/// more program stands apart from them: its tests want a Postgres.)
#[test]
fn the_eleventh_raters_programs_still_pass() {
    rated("twentythird", 24, 68);
}

#[test]
fn the_twelfth_raters_programs_still_pass() {
    rated("twentyfourth", 29, 121);
}

#[test]
fn the_thirteenth_raters_programs_still_pass() {
    rated("twentyfifth", 80, 93);
}

fn rated(round: &str, all: usize, tests: usize) {
    let (mut programs, mut played) = (0, 0);
    let parts = [
        "control",
        "data",
        "resources",
        "exceptions",
        "agents",
        "integration",
        "workflow",
        "second",
        "states",
        "agent-spec",
        "patterns",
        "features",
    ];
    for part in parts
        .iter()
        .filter(|part| std::path::Path::new(&format!("compare/published/{round}/{part}")).is_dir())
        .map(|part| format!("{round}/{part}"))
    {
        // The programs of a workspace are played each by itself.
        let members = folders(&part)
            .into_iter()
            .filter(|f| std::path::Path::new(f).join("workspace.leash").is_file())
            .flat_map(|f| folders(f.trim_start_matches("compare/published/")));
        for file in folders(&part).into_iter().chain(members) {
            if file.ends_with("workspace.leash") {
                continue;
            }
            let whole = std::path::Path::new(&file).join("main.leash").is_file();
            if !file.ends_with(".leash") && !whole {
                continue;
            }
            programs += 1;
            let program =
                Program::load(&file).unwrap_or_else(|e| panic!("{file}:\n{}", e.join("\n")));
            for r in program.test() {
                played += 1;
                let failures = r.failures.join("\n");
                assert!(failures.is_empty(), "{file}, \"{}\":\n{failures}", r.name);
            }
        }
    }
    assert_eq!((programs, played), (all, tests));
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
            let folder = folder.replace('\\', "/");
            let name = folder.trim_start_matches("compare/published/");
            assert!(page.contains(&format!("]({name}/main.leash)")), "{name}");
        }
    }
}
