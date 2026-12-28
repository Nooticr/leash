//! How long a step is tried again (`retry for`, `plus`, `jitter 1s to 5s`),
//! and a policy said once and used by name (`failures patient { ... }`).

use leash::Program;
use std::path::PathBuf;
use std::process::Command;

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

fn all_pass(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    for _ in 0..2 {
        let all = p.test();
        assert!(!all.is_empty());
        for r in all {
            let said = r.failures.join("\n");
            assert!(r.failures.is_empty(), "\"{}\":\n{said}", r.name);
        }
    }
}

const SHOP: &str = r#"
use roles { owner, clerk }
api shop {
  url: "https://shop.example"
  tool stock(item: Text) -> Int get "/stock/{item}" "How many are left."
  tool parcel(order: Text) -> Text once post "/parcels" "Orders a parcel."
}
"#;

fn shop(rest: &str) -> String {
    format!("{SHOP}{rest}")
}

#[test]
fn a_policy_said_once_holds_wherever_it_is_named_and_what_a_step_says_itself_holds_first() {
    all_pass(&shop(
        r#"
main(item: Text = "lamp") -> Text {
  call stock(item: item) -> left: Int? { on fail as patient }
  parcel = try {
    call parcel(order: item) -> n: Text
    yield n
  } on fail validation { skip }
    on fail as patient
  return "{left ?? 0} {parcel ?? "none"} {work(parcel).attempts}"
}

failures patient {
  on fail transient { retry 3 backoff 2s plus 3s up to 6s }
  on fail quota     { retry for 10m backoff 1m by 1 }
  on fail           { notify owner "{failed_tool}: {failure_reason}"  skip }
}

test "the waits grow by three seconds" {
  run main() as owner
  tool stock fails "503 busy" then fails "503 busy" then fails "503 busy" then returns 4
  tool parcel returns "P-1"
  expect result == "4 P-1 1"
  expect event wait.started 3 times
}

test "a quota is waited for ten minutes, and no longer" {
  run main() as owner
  tool stock returns 1
  tool parcel fails "429 slow down"
  expect result == "1 none 11"
  expect notified owner "shop.parcel"
}

test "what the step says of a kind holds, whatever the policy says" {
  run main() as owner
  tool stock returns 1
  tool parcel fails "422 no"
  expect result == "1 none 1"
  expect !notified owner
}
"#,
    ));
}

#[test]
fn an_agent_and_a_workflow_take_a_policy_by_name_and_a_person_asked_may_say_once_more() {
    all_pass(
        r#"
use roles { owner }
failures model_down {
  on fail transient {
    retry for 5m backoff 1m by 1
    notify owner "down: {failure_reason}"
    ask owner "Again?" { retry | abort }
  }
}
agent writer { provider: anthropic  model: "claude-haiku-5-5"  on fail as model_down }
agent other  { provider: anthropic  model: "claude-haiku-5-5" }

main(x: Text = "a") -> Text {
  task draft -> out: Text { by: writer  goal: "Write {x}"  ensure out.words < 100 }
  return out
}

workflow second(x: Text = "a") -> Text {
  on fail as model_down
  task draft2 -> out: Text { by: other  goal: "Write {x}"  ensure out.words < 100 }
  return out
}

test "asked once the five minutes are over, and tried once more after a yes" {
  run main() as owner
  task draft fails "503 overloaded"
  answer draft with retry as owner
  expect waiting
  expect event task.attempt_failed 7 times
}

test "a workflow's tasks have it" {
  run second() as owner
  task draft2 fails "503 overloaded"
  answer draft2 with abort as owner
  expect failed
  expect event task.attempt_failed 6 times
}
"#,
    );
}

#[test]
fn a_wait_is_made_longer_by_a_part_between_the_two_said_and_is_the_same_when_played_again() {
    let src = shop(
        r#"
main -> Int {
  call stock(item: "lamp") -> left: Int { on fail { retry 6 backoff 10s by 1 jitter 1s to 5s } }
  return left
}
test "x" {
  run main() as owner
  tool stock fails "503 busy" then fails "503 busy" then fails "503 busy" then fails "503 busy" then returns 4
  expect result == 4
  expect event wait.started 4 times
}
"#,
    );
    all_pass(&src);
    let r = leash::failure::retries(&acts(&src));
    let all: Vec<u64> = (1..40).map(|n| r.held_ms(n, "a run")).collect();
    assert!(
        all.iter().all(|ms| (11_000..=15_000).contains(ms)),
        "{all:?}"
    );
    assert!(all.iter().any(|ms| *ms < 12_000) && all.iter().any(|ms| *ms > 14_000));
    assert_eq!(
        all,
        (1..40).map(|n| r.held_ms(n, "a run")).collect::<Vec<_>>()
    );
}

/// Waits that are told apart in other ways: the whole of one, or reckoned
/// from the one before. None is ever longer than `up to`.
#[test]
fn a_wait_is_spread_over_the_whole_of_it_or_from_the_one_before() {
    let of = |how: &str| {
        let src = format!("main -> Int {{ call stock(item: \"lamp\") -> left: Int {{ on fail {{ retry 9 {how} }} }}  return left }}\n");
        leash::failure::retries(&acts(&shop(&src)))
    };
    let waits = |how: &str, n: u32| -> Vec<u64> {
        let r = of(how);
        (0..400)
            .map(|k| r.held_ms(n, &format!("run {k}")))
            .collect()
    };
    // The whole of it: from nothing to what the wait would have been.
    let all = waits("backoff 10s up to 30s jitter full", 3);
    assert!(all.iter().all(|ms| *ms <= 30_000));
    assert!(all.iter().any(|ms| *ms < 1_500) && all.iter().any(|ms| *ms > 28_500));
    // `equal` is the half that `jitter` alone is.
    assert_eq!(
        waits("backoff 10s jitter equal", 2),
        waits("backoff 10s jitter", 2)
    );
    // From the first wait to three times the one before.
    let how = "backoff 1s by 3 up to 20s jitter decorrelated";
    let first = waits(how, 1);
    assert!(
        first.iter().all(|ms| (1_000..=3_000).contains(ms)),
        "{first:?}"
    );
    let later = waits(how, 8);
    assert!(later.iter().all(|ms| (1_000..=20_000).contains(ms)));
    assert!(later.iter().any(|ms| *ms < 3_000) && later.iter().any(|ms| *ms > 15_000));
    let r = of(how);
    for k in 0..200 {
        let run = format!("run {k}");
        for n in 1..12 {
            let (was, is) = (r.held_ms(n, &run), r.held_ms(n + 1, &run));
            assert!(is <= (was * 3).min(20_000), "{run} {n}: {was} then {is}");
        }
    }
    // What is added stays under `up to`, and still tells the runs apart.
    let all = waits("backoff 10s up to 30s jitter 1s to 5s", 6);
    assert!(
        all.iter().all(|ms| (26_000..=30_000).contains(ms)),
        "{all:?}"
    );
    assert!(all.iter().any(|ms| *ms < 27_000) && all.iter().any(|ms| *ms > 29_000));
    // Nor is any shorter than the first wait, however much may be added.
    for (how, first, up) in [
        ("backoff 1s up to 4s jitter 1s to 5s", 1_000, 4_000),
        ("backoff 500ms up to 1s jitter 0s to 900ms", 500, 1_000),
        ("backoff 2s up to 2s jitter 0s to 1s", 2_000, 2_000),
    ] {
        for n in [1, 2, 7] {
            let all = waits(how, n);
            let held = |ms: &u64| (first..=up).contains(ms);
            assert!(all.iter().all(held), "{how}, {n}: {all:?}");
            let (least, most) = (all.iter().min().unwrap(), all.iter().max().unwrap());
            assert!(most - least >= (up - first) / 2, "{how}, {n}: {all:?}");
        }
    }
}

/// What the first `call` of `main` says of its failures.
fn acts(src: &str) -> Vec<leash::ast::Action> {
    let f = leash::parser::parse_file(src).unwrap();
    let w = f.workflows.iter().find(|w| w.name == "main").unwrap();
    let call = w.body.steps.iter().find_map(|s| match s {
        leash::ast::Step::Call(c) => c.on_fail.clone(),
        _ => None,
    });
    call.unwrap()
}

#[test]
fn a_backoff_grows_by_a_factor_or_by_a_time() {
    let waits = |how: &str| {
        let src = shop(&format!(
            "main -> Int {{ call stock(item: \"a\") -> n: Int {{ on fail {{ retry 9 backoff {how} }} }}  return n }}"
        ));
        let r = leash::failure::retries(&acts(&src));
        (1..6).map(|n| r.held_ms(n, "x") / 1000).collect::<Vec<_>>()
    };
    assert_eq!(waits("2s"), [2, 4, 8, 16, 32]);
    assert_eq!(waits("2s by 1"), [2, 2, 2, 2, 2]);
    assert_eq!(waits("2s plus 2s"), [2, 4, 6, 8, 10]);
    assert_eq!(waits("2s plus 5s up to 15s"), [2, 7, 12, 15, 15]);
}

#[test]
fn a_policy_is_reached_by_its_path_from_another_folder_when_it_is_public() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("patient");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("care")).unwrap();
    let main = |name: &str| {
        format!(
            r#"{SHOP}
main -> Text {{
  call stock(item: "lamp") -> left: Int? {{ on fail as {name} }}
  return "{{left ?? 0}}"
}}
test "a" {{ run main() as owner  tool stock fails "503 busy" then returns 3  expect result == "3" }}
test "b" {{ run main() as owner  tool stock fails "422 no"  expect result == "0"  expect notified owner "7 for you" }}
"#
        )
    };
    let retry = r#"
public failures gentle { on fail transient { retry 2 backoff 1s }  on fail { notify owner "{seven()} for you"  skip } }
failures hidden { on fail { skip } }
fn seven() -> Int { 7 }
"#;
    std::fs::write(dir.join("care/retry.leash"), retry).unwrap();
    let play = |what: &str, name: &str| {
        std::fs::write(dir.join("main.leash"), main(name)).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args([what, "main.leash"])
            .current_dir(&dir)
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        (
            out.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    };
    let (ok, said) = play("test", "care::retry::gentle");
    assert!(ok, "{said}");
    // What nothing uses is said, once for each.
    let (_, said) = play("check", "care::retry::gentle");
    assert!(
        said.contains("`failures care::retry::hidden` is used by nothing"),
        "{said}"
    );
    let (ok, said) = play("check", "care::retry::hidden");
    assert!(
        !ok && said.contains("is private to `care::retry`"),
        "{said}"
    );
    let (ok, said) = play("check", "gentle");
    assert!(
        !ok && said.contains("(there is `care::retry::gentle`)"),
        "{said}"
    );
}

#[test]
fn what_is_written_wrong_is_told_with_the_right_form() {
    let call = |policy: &str| {
        shop(&format!(
            "{policy}\nmain -> Int {{ call stock(item: \"a\") -> n: Int {{ on fail as it }}  return n }}"
        ))
    };
    refused(
        &call(""),
        "the program has no `failures it`: declare it at the top of a file",
    );
    refused(
        &call("failures its { on fail { retry 2 } }"),
        "(did you mean `its`?)",
    );
    refused(&call("failures it { }"), "`failures it` is empty");
    refused(
        &call("failures it { retry 3 }"),
        "holds what is done when something fails",
    );
    refused(
        &call("failures b { on fail { abort } }\nfailures it { on fail as b }"),
        "it does not go on with another by name",
    );
    refused(
        &call("failures it { on fail { abort } }\nfailures it { on fail { abort } }"),
        "`failures it` is declared twice",
    );
    refused(
        &call("failures it { on fail transient { retry for 10m } }"),
        "`retry for` says how long it waits between two tries",
    );
    refused(
        &call("failures it { on fail { retry 2 backoff 2s by 3 plus 2s } }"),
        "not by both",
    );
    refused(
        &call("failures it { on fail { retry 2 backoff 2s jitter 5s to 1s } }"),
        "goes on with the most it adds",
    );
    refused(
        &call("failures it { on fail { retry for } }"),
        "`retry for` takes how long it is tried again",
    );
}
