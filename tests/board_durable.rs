//! The board in a file (`FileBoard`): writers never interleave, a writer
//! that dies holds nothing, and a post that returned is never lost, whatever
//! moment a process is killed at.

use leash::board::{Board, FileBoard};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-board-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn count(board: &FileBoard) -> i64 {
    board
        .read()
        .unwrap()
        .get("n")
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

/// Eight writers, each with a board of its own over one file, add to one
/// figure and append to one kept list at once: every addition and every
/// item is there at the end, once.
#[test]
fn writers_at_once_never_lose_each_others_writes() {
    let d = dir("concurrent");
    let path = d.join("board.json");
    let (writers, each) = (8, 40);
    let handles: Vec<_> = (0..writers)
        .map(|w| {
            let path = path.clone();
            std::thread::spawn(move || {
                let board = FileBoard(path);
                for i in 0..each {
                    board
                        .post(&format!("w{w}-{i}"), "n", true, &json!(1), &json!(0))
                        .unwrap();
                    board
                        .keep(&mut |doc| {
                            // Read, think, write: a writer that read before
                            // another wrote would drop the other's item.
                            let mut list = doc["items"].as_array().cloned().unwrap_or_default();
                            std::thread::sleep(Duration::from_micros(200));
                            list.push(json!(format!("w{w}-{i}")));
                            doc["items"] = Value::Array(list);
                            Ok(Value::Null)
                        })
                        .unwrap();
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let board = FileBoard(path.clone());
    assert_eq!(count(&board), writers * each);
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let items = doc["kept"]["items"].as_array().unwrap();
    assert_eq!(items.len() as i64, writers * each);
    let unique: std::collections::HashSet<&Value> = items.iter().collect();
    assert_eq!(unique.len(), items.len());
    // A post played again (same key) counts once.
    board.post("w0-0", "n", true, &json!(1), &json!(0)).unwrap();
    assert_eq!(count(&board), writers * each);
}

/// A writer that holds the board for longer than the old 20 seconds' grace
/// is not robbed of it: the other waits, then writes after it.
#[test]
fn a_held_lock_is_waited_for_and_never_taken() {
    let d = dir("held");
    let path = d.join("board.json");
    let holder = {
        let path = path.clone();
        std::thread::spawn(move || {
            FileBoard(path)
                .keep(&mut |doc| {
                    let before = doc["log"].as_array().cloned().unwrap_or_default();
                    std::thread::sleep(Duration::from_secs(21));
                    let mut after = before;
                    after.push(json!("holder"));
                    doc["log"] = Value::Array(after);
                    Ok(Value::Null)
                })
                .unwrap()
        })
    };
    std::thread::sleep(Duration::from_millis(200));
    let began = Instant::now();
    FileBoard(path.clone())
        .keep(&mut |doc| {
            let mut log = doc["log"].as_array().cloned().unwrap_or_default();
            log.push(json!("second"));
            doc["log"] = Value::Array(log);
            Ok(Value::Null)
        })
        .unwrap();
    assert!(
        began.elapsed() >= Duration::from_secs(20),
        "it did not wait"
    );
    holder.join().unwrap();
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(doc["kept"]["log"], json!(["holder", "second"]));
}

/// What a writer that died leaves beside the board (its lock file, a
/// temporary file half written) stops no one and is never read as the board.
#[test]
fn what_a_dead_writer_leaves_stops_nothing() {
    let d = dir("leftovers");
    let path = d.join("board.json");
    let board = FileBoard(path.clone());
    board.post("a", "n", true, &json!(5), &json!(0)).unwrap();
    std::fs::write(d.join("board.lock"), "").unwrap();
    std::fs::write(d.join(".board.json.99999.0.tmp"), "{\"values\": {\"n\": 10").unwrap();
    let began = Instant::now();
    board.post("b", "n", true, &json!(1), &json!(0)).unwrap();
    assert!(began.elapsed() < Duration::from_secs(2));
    assert_eq!(count(&board), 6);
}

/// A temporary file a writer that died left long ago is removed by the next
/// process that writes the board; one young enough to be a live writer's is
/// not touched.
#[test]
fn a_dead_writers_old_temporary_file_is_cleared() {
    let d = dir("sweep");
    let path = d.join("board.json");
    let old = d.join(".board.json.4242.0.tmp");
    let young = d.join(".board.json.4243.0.tmp");
    let other = d.join(".notes.json.4242.0.tmp");
    for f in [&old, &young, &other] {
        std::fs::write(f, "{").unwrap();
    }
    let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    for f in [&old, &other] {
        std::fs::File::options()
            .write(true)
            .open(f)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
    }
    FileBoard(path)
        .post("a", "n", true, &json!(1), &json!(0))
        .unwrap();
    assert!(!old.exists(), "a dead writer's file was left");
    assert!(
        young.exists(),
        "a file a live writer may be writing was removed"
    );
    assert!(other.exists(), "another file's was removed");
}

/// The child of the next test: posts +1 under a fresh key, says `ack n`
/// once each post has returned, until it is killed.
#[test]
fn child_writes_until_killed() {
    let Ok(path) = std::env::var("LEASH_BOARD_CHILD") else {
        return;
    };
    let board = FileBoard(PathBuf::from(path));
    let pid = std::process::id();
    for i in 0.. {
        let n = board
            .post(&format!("{pid}-{i}"), "n", true, &json!(1), &json!(0))
            .unwrap();
        println!("ack {}", n.as_i64().unwrap());
    }
}

fn spawn_child(path: &Path) -> std::process::Child {
    Command::new(std::env::current_exe().unwrap())
        .args([
            "child_writes_until_killed",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("LEASH_BOARD_CHILD", path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Processes killed at whatever moment (mid-write, between the write and
/// the rename, holding the lock): the board is always a whole board, and
/// every post a process was told had happened is in it.
#[test]
fn a_kill_at_any_moment_loses_nothing_acknowledged() {
    let d = dir("killed");
    let path = d.join("board.json");
    let mut acked: i64 = 0;
    for round in 0..12 {
        // Two writers at once, so that one is often killed holding the lock.
        let mut kids: Vec<_> = (0..2).map(|_| spawn_child(&path)).collect();
        let readers: Vec<_> = kids
            .iter_mut()
            .map(|k| {
                let out = k.stdout.take().unwrap();
                std::thread::spawn(move || {
                    let mut last = 0i64;
                    for line in BufReader::new(out).lines().map_while(Result::ok) {
                        if let Some(n) = line.strip_prefix("ack ") {
                            last = last.max(n.parse().unwrap());
                        }
                    }
                    last
                })
            })
            .collect();
        std::thread::sleep(Duration::from_millis(40 + (round * 37) % 150));
        for k in &mut kids {
            let _ = k.kill();
            let _ = k.wait();
        }
        for r in readers {
            acked = acked.max(r.join().unwrap());
        }
        let board = FileBoard(path.clone());
        let now = count(&board);
        assert!(
            now >= acked,
            "round {round}: the board holds {now}, and {acked} had been acknowledged"
        );
        // And it is still a board a writer can go on with.
        board
            .post(&format!("parent-{round}"), "n", true, &json!(1), &json!(0))
            .unwrap();
        acked = acked.max(now + 1);
    }
    assert!(acked > 12, "the children never wrote: {acked}");
}
