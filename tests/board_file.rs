//! The board in a file (`board::FileBoard`): a small one is one file written whole, a large
//! one is a file and the changes made since, and no writer's change is lost either way:
//! through many threads, several processes' eyes, a writer that died half way, and a file
//! that is folded in the middle of it all.

use leash::board::{kept, Board, FileBoard};
use leash::keep::Op;
use leash::memory::Mop;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-board-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A board of so many accounts, each with its two notes.
fn large(dir: &Path, accounts: usize) -> FileBoard {
    let notes: serde_json::Map<String, Value> = (0..accounts)
        .map(|i| {
            let words = format!("the account of u{i}, and what it did last");
            let one = json!({"points": {"value": 1, "version": 1, "at": 1, "by": "r"},
                "words": {"value": words, "version": 1, "at": 1, "by": "r"}});
            (format!("account(\"u{i}\")"), one)
        })
        .collect();
    let board = json!({"values": {}, "applied": [],
        "kept": {"notes": notes, "queues": {}, "memory": {}, "results": []}});
    std::fs::write(dir.join("board.json"), board.to_string()).unwrap();
    FileBoard(dir.join("board.json"))
}

fn add(board: &FileBoard, key: &str, who: &str) -> Value {
    let op = Op::Write {
        workflow: format!("account(\"{who}\")"),
        name: "points".into(),
        value: json!(1),
        add: true,
        expect: None,
        start: json!(0),
        run: "r2".into(),
        was: false,
    };
    kept(board, key, &op, 5).unwrap()["value"].clone()
}

fn points(board: &FileBoard, who: &str) -> Value {
    let op = Op::Notes {
        workflow: format!("account(\"{who}\")"),
    };
    kept(board, "", &op, 5).unwrap()["points"]["value"].clone()
}

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// What a process that never saw the board reads of it: another path to the same file.
fn afresh(dir: &Path, n: usize) -> FileBoard {
    let mut p = dir.to_path_buf();
    for _ in 0..n + 1 {
        p = p.join("..").join(dir.file_name().unwrap());
    }
    FileBoard(p.join("board.json"))
}

#[test]
fn a_small_board_is_one_file_as_it_always_was() {
    let dir = folder("small");
    let board = large(&dir, 3);
    assert_eq!(add(&board, "a", "u1"), 2);
    let held: Value = serde_json::from_str(&read(dir.join("board.json"))).unwrap();
    assert_eq!(
        held["kept"]["notes"]["account(\"u1\")"]["points"]["value"],
        2
    );
    assert!(!dir.join("board.json.log").exists());
}

#[test]
fn a_large_board_writes_what_changed_and_nothing_else() {
    let dir = folder("large");
    let board = large(&dir, 1700);
    // The first change writes it the other way; the next are added.
    add(&board, "a", "u1");
    let whole = read(dir.join("board.json"));
    assert!(whole.starts_with("{\"log\":"), "{}", &whole[..40]);
    for i in 0..50 {
        add(&board, &format!("k{i}"), "u7");
    }
    assert_eq!(read(dir.join("board.json")), whole, "not written again");
    let log = read(dir.join("board.json.log"));
    assert!(log.len() < 20_000, "{}", log.len());
    assert_eq!(points(&board, "u7"), 51);
    assert_eq!(
        points(&afresh(&dir, 0), "u7"),
        51,
        "read from the disk alone"
    );
    // The same step twice counts once, whoever asks.
    assert_eq!(add(&afresh(&dir, 1), "k3", "u7"), add(&board, "k3", "u7"));
    assert_eq!(points(&board, "u7"), 51);
    // A figure too.
    let post = |b: &FileBoard| b.post("p1", "sold", true, &json!(5), &json!(0)).unwrap();
    assert_eq!((post(&board), post(&afresh(&dir, 2))), (json!(5), json!(5)));
    assert_eq!(board.read().unwrap()["sold"], 5);
}

/// What is refused changes nothing, and the board goes on as it was.
#[test]
fn a_change_that_is_refused_leaves_the_board_as_it_was() {
    let dir = folder("refused");
    let board = large(&dir, 1700);
    add(&board, "a", "u1");
    let stale = Op::Write {
        workflow: "account(\"u1\")".into(),
        name: "points".into(),
        value: json!(9),
        add: false,
        expect: Some(1),
        start: json!(0),
        run: "r3".into(),
        was: false,
    };
    let log = read(dir.join("board.json.log"));
    assert!(kept(&board, "b", &stale, 5)
        .unwrap_err()
        .contains("made it version 2"));
    assert_eq!(read(dir.join("board.json.log")), log);
    assert_eq!(
        (points(&board, "u1"), points(&afresh(&dir, 0), "u1")),
        (json!(2), json!(2))
    );
}

/// Two that hold the board each on its own, turn by turn, and its folding between.
#[test]
fn each_sees_what_the_other_wrote() {
    let dir = folder("two");
    let (one, two) = (large(&dir, 1700), afresh(&dir, 0));
    for i in 0..40 {
        assert_eq!(add(&one, &format!("a{i}"), "u9"), 2 * i + 2);
        assert_eq!(add(&two, &format!("b{i}"), "u9"), 2 * i + 3);
        if i % 13 == 0 {
            one.settle().unwrap();
            assert!(!dir.join("board.json.log").exists());
        }
    }
    assert_eq!(points(&two, "u9"), 81);
}

#[test]
fn many_at_once_lose_nothing() {
    let dir = folder("many");
    large(&dir, 1700);
    std::thread::scope(|s| {
        for t in 0..8 {
            let board = afresh(&dir, t % 3);
            s.spawn(move || {
                for i in 0..60 {
                    add(&board, &format!("{t}-{i}"), "u5");
                    add(&board, &format!("{t}-{i}-own"), &format!("u{}", 100 + t));
                }
            });
        }
    });
    let board = afresh(&dir, 4);
    assert_eq!(points(&board, "u5"), 481);
    assert_eq!(points(&board, "u103"), 61);
}

/// The log grows until it is as long as the board, and is then folded into it.
#[test]
fn the_log_does_not_grow_without_end() {
    let dir = folder("folds");
    let board = large(&dir, 1700);
    let long = "x".repeat(40_000);
    let mut most = 0;
    for i in 0..120 {
        let op = Op::NoteSet {
            workflow: "main".into(),
            name: "long".into(),
            value: json!(format!("{i}{long}")),
        };
        kept(&board, "", &op, 5).unwrap();
        let len = std::fs::metadata(dir.join("board.json.log")).map_or(0, |m| m.len());
        most = most.max(len);
    }
    assert!(most > 500_000 && most < 1_200_000, "{most}");
    let op = Op::Notes {
        workflow: "main".into(),
    };
    let now = kept(&afresh(&dir, 0), "", &op, 5).unwrap();
    assert!(now["long"]["value"].as_str().unwrap().starts_with("119x"));
    assert_eq!(points(&board, "u1699"), 1);
}

/// A writer that died in the middle of its line never said it was done.
#[test]
fn half_a_change_is_none() {
    let dir = folder("half");
    let board = large(&dir, 1700);
    add(&board, "a", "u1");
    add(&board, "b", "u1");
    let log = dir.join("board.json.log");
    let good = read(&log);
    for torn in [
        "{\"set\":[[[\"notes\",\"account(",
        "{\"set\":[[[\"no\u{0}\u{0}\n",
    ] {
        std::fs::write(&log, format!("{good}{torn}")).unwrap();
        assert_eq!(points(&afresh(&dir, 0), "u1"), 3, "one that was not there");
        assert_eq!(points(&board, "u1"), 3, "one that was");
    }
    // The next change takes its place.
    assert_eq!(add(&board, "c", "u1"), 4);
    assert_eq!(points(&afresh(&dir, 1), "u1"), 4);
    assert!(read(&log).starts_with(&good) && read(&log).ends_with("}\n"));
    // Damage in the middle is said, not passed over.
    std::fs::write(&log, read(&log).replacen("\"set\"", "\"se", 1)).unwrap();
    let op = Op::Notes {
        workflow: "x".into(),
    };
    let why = kept(&afresh(&dir, 2), "", &op, 5).unwrap_err();
    assert!(why.contains("board.json.log: damaged after"), "{why}");
}

/// A writer that died between the board written anew and the log of the one before it.
#[test]
fn a_log_of_the_board_before_is_not_read() {
    let dir = folder("before");
    let board = large(&dir, 1700);
    add(&board, "a", "u1");
    add(&board, "b", "u1");
    let log = read(dir.join("board.json.log"));
    board.settle().unwrap();
    std::fs::write(dir.join("board.json.log"), log).unwrap();
    assert_eq!(points(&afresh(&dir, 0), "u1"), 3);
    assert_eq!(points(&board, "u1"), 3);
    assert_eq!(add(&board, "c", "u1"), 4);
    assert_eq!(points(&afresh(&dir, 1), "u1"), 4);
}

/// What a person has erased is in neither file.
#[test]
fn what_is_erased_is_gone_from_the_disk() {
    let dir = folder("erased");
    let board = large(&dir, 1700);
    let put = Op::Memory(Mop::Put {
        was: false,
        memory: "clients".into(),
        key: "ana".into(),
        value: json!({"iban": "FR7612345"}),
        expect: 0,
        run: "r".into(),
    });
    // The first change writes the board anew, the next is added to its log.
    add(&board, "a", "u1");
    kept(&board, "k", &put, 5).unwrap();
    assert!(read(dir.join("board.json.log")).contains("FR7612345"));
    let erase = Op::Memory(Mop::Erase {
        memory: "clients".into(),
        key: "ana".into(),
        by: "dana".into(),
    });
    kept(&board, "", &erase, 6).unwrap();
    for name in ["board.json", "board.json.log"] {
        assert!(!read(dir.join(name)).contains("FR7612345"), "{name}");
    }
    assert_eq!(points(&board, "u1"), 2);
}

/// A board that shrinks is one file again; a file that is no board is refused.
#[test]
fn back_to_one_file_and_what_is_no_board() {
    let dir = folder("back");
    let board = large(&dir, 1700);
    add(&board, "a", "u1");
    for i in 0..1700 {
        if i != 1 {
            let op = Op::NoteClear {
                workflow: format!("account(\"u{i}\")"),
                name: None,
            };
            // Cleared one by one with `kept`, each would write the whole anew.
            board
                .keep(&mut |doc| leash::keep::apply(doc, "", &op, 5))
                .unwrap();
        }
        if i > 20 {
            break;
        }
    }
    board
        .keep(&mut |doc| {
            let one = doc["notes"]["account(\"u1\")"].clone();
            doc["notes"] = json!({"account(\"u1\")": one});
            Ok(Value::Null)
        })
        .unwrap();
    board.settle().unwrap();
    let held: Value = serde_json::from_str(&read(dir.join("board.json"))).unwrap();
    assert_eq!(
        held["kept"]["notes"]["account(\"u1\")"]["points"]["value"],
        2
    );
    assert!(!dir.join("board.json.log").exists());
    std::fs::write(dir.join("board.json"), "{\"log\": 3, \"board\": []}").unwrap();
    let why = board.read().unwrap_err();
    assert!(why.contains("not a board"), "{why}");
}

/// Changes that threads make while the board is busy are written together, and none of
/// them returns before its own is on the disk.
#[test]
fn what_is_written_together_is_there_when_each_returns() {
    for accounts in [1, 4000] {
        let dir = folder(&format!("together-{accounts}"));
        large(&dir, accounts);
        std::thread::scope(|go| {
            for t in 0..24 {
                let dir = &dir;
                go.spawn(move || {
                    let board = FileBoard(dir.join("board.json"));
                    for i in 0..12 {
                        let now = add(&board, &format!("k{t}-{i}"), "u0").as_i64().unwrap();
                        // As one finds it who knows of it by the disk alone.
                        let there = points(&afresh(dir, 1 + t % 3), "u0").as_i64().unwrap();
                        assert!(there >= now, "{there} on the disk, {now} said");
                    }
                });
            }
        });
        assert_eq!(points(&afresh(&dir, 9), "u0"), 1 + 24 * 12);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// One of them that panics takes nobody with it.
#[test]
fn one_that_panics_leaves_the_others_theirs() {
    let dir = folder("panics");
    large(&dir, 3);
    std::thread::scope(|go| {
        for t in 0..16 {
            let dir = &dir;
            go.spawn(move || {
                let board = FileBoard(dir.join("board.json"));
                for i in 0..10 {
                    if (t + i) % 5 == 0 {
                        let mut falls = |_: &mut Value| -> Result<Value, String> {
                            std::panic::resume_unwind(Box::new("on purpose"))
                        };
                        let falls = std::panic::AssertUnwindSafe(|| board.keep(&mut falls));
                        assert!(std::panic::catch_unwind(falls).is_err());
                    } else {
                        add(&board, &format!("k{t}-{i}"), "u1");
                    }
                }
            });
        }
    });
    assert_eq!(points(&afresh(&dir, 1), "u1"), 1 + 16 * 8);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where what they changed cannot be written, each of them hears of it, and the board is as
/// it was.
#[cfg(target_os = "linux")]
#[test]
fn what_cannot_be_written_never_was_for_any_of_them() {
    let dir = folder("full");
    let board = large(&dir, 4000);
    // Its first change makes it a board with a log beside it.
    add(&board, "first", "u2");
    let log = dir.join("board.json.log");
    let _ = std::fs::remove_file(&log);
    std::os::unix::fs::symlink("/dev/full", &log).unwrap();
    std::thread::scope(|go| {
        for t in 0..12 {
            let dir = &dir;
            go.spawn(move || {
                let op = Op::Write {
                    workflow: "account(\"u2\")".into(),
                    name: "points".into(),
                    value: json!(1),
                    add: true,
                    expect: None,
                    start: json!(0),
                    run: "r2".into(),
                    was: false,
                };
                let board = FileBoard(dir.join("board.json"));
                let said = kept(&board, &format!("k{t}"), &op, 5);
                assert!(said.is_err(), "{said:?}");
            });
        }
    });
    std::fs::remove_file(&log).unwrap();
    assert_eq!(points(&board, "u2"), 2);
    assert_eq!(add(&board, "again", "u2"), 3);
    assert_eq!(points(&afresh(&dir, 1), "u2"), 3);
    let _ = std::fs::remove_dir_all(&dir);
}
