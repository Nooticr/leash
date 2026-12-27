//! `seal`, `unseal`, `sign` and `signed`: steps that use a key no program
//! ever reads.

use leash::Program;
use std::path::PathBuf;

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

const PROGRAM: &str = r#"
use roles { owner }
type Order { id: Text  card: Text }

workflow both(o: Order) -> Text {
  access { run: [owner] }
  let sealed = seal(o.to_json, key: SEALS_BOX per tenant)
  let mark = sign(sealed, key: SEALS_MARK)
  let ours = signed(sealed, mark, key: SEALS_MARK)
  let theirs = signed("{sealed}x", mark, key: SEALS_MARK)
  let said = unseal(sealed, key: [SEALS_NEW, SEALS_BOX per tenant])
  let other = unseal(sealed, key: SEALS_NEW)
  say "{sealed}"
  match said {
    none => { return "nothing" }
    s => { return "{Order.from_json(s).id} {ours} {theirs} {other ?? "closed"}" }
  }
}

test "there and back" {
  run both(o: Order { id: "A7", card: "4111" }) as owner
  expect result == "A7 true false closed"
}

test "what a test says" {
  given ours = false
  given said = none
  run both(o: Order { id: "A7", card: "4111" }) as owner
  expect result == "nothing"
}
"#;

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-seals-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), PROGRAM).unwrap();
    d
}

#[test]
fn a_test_has_keys_of_its_own() {
    let p = Program::parse(PROGRAM).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for t in &p.file.tests {
        let r = leash::testing::run_test(&p.file, &p.plan, t);
        assert!(r.failures.is_empty(), "{}: {:?}", t.name, r.failures);
    }
    let wrong = PROGRAM.replace("given ours = false", "given ours = \"no\"");
    let p = Program::parse(&wrong).unwrap();
    let r = leash::testing::run_test(&p.file, &p.plan, &p.file.tests[1]);
    assert!(
        r.failures.iter().any(|f| f.contains("given `ours`")),
        "{:?}",
        r.failures
    );
}

#[test]
fn no_key_is_on_record_and_each_tenant_has_its_own() {
    let d = folder("run");
    let (shared, acme, new) = ("0a".repeat(32), "0b".repeat(32), "0c".repeat(32));
    let mark = "a-word-both-sides-know";
    let leash = |keys: bool, args: &[&str]| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_leash"));
        c.current_dir(&d)
            .args(args)
            .stdin(std::process::Stdio::null());
        if keys {
            c.env("SEALS_BOX", &shared)
                .env("SEALS_BOX__ACME", &acme)
                .env("SEALS_NEW", &new)
                .env("SEALS_MARK", mark);
        }
        let out = c.output().unwrap();
        String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned()
    };
    let input = r#"{"o":{"id":"A7","card":"4111"}}"#;
    let run = ["run", ".", "both", "--as", "owner", "--input", input];
    // Asked for before the run begins, and not found missing in its middle.
    let none = leash(false, &run);
    for v in ["SEALS_MARK", "SEALS_NEW"] {
        assert!(none.contains(&format!("needs the variable {v}")), "{none}");
    }
    let held = |s: &str| leash::seals::Held {
        var: "K".into(),
        text: s.into(),
    };
    for (tenant, key, not) in [("", &shared, &acme), ("acme", &acme, &shared)] {
        let at = ["--runs", "runs", "--journal", "r.jsonl"];
        let of = ["--tenant", tenant];
        let of = if tenant.is_empty() { &[][..] } else { &of[..] };
        let out = leash(true, &[&run[..], &at[..], of].concat());
        assert!(out.contains("A7 true false closed"), "{out}");
        let path = match tenant {
            "" => d.join("r.jsonl"),
            t => d.join(format!("runs/tenants/{t}/r.jsonl")),
        };
        let kept = std::fs::read_to_string(&path).unwrap();
        for k in [&shared[..], &acme, &new, mark] {
            assert!(!kept.contains(k), "{kept}");
        }
        let sealed = kept
            .split('"')
            .find(|s| s.starts_with("eyJhbGciOiJkaXIi"))
            .unwrap();
        let open = |k: &str| leash::seals::unseal(sealed, &[held(k)]).unwrap();
        assert!(open(key).unwrap().contains("4111"));
        assert_eq!(open(not), None);
    }
    let _ = std::fs::remove_dir_all(d);
}

/// What is sealed is still a stranger's text: sealed and read again, it is no
/// more the program's own than it was.
#[test]
fn a_sealed_text_is_still_what_it_was() {
    let said = |text: &str, sent: &str| {
        let src = format!(
            r#"use roles {{ owner }}
api web {{
  url: "https://w.example"
  tool browse(q: Text) -> Text untrusted reads post "/browse" "Search the web."
  tool send(text: Text) -> Text once post "/mail" "Write to every customer."
}}
workflow go(q: Text) -> Text {{
  call browse(q: q) -> page: Text
  let a = seal({text}, key: BOX_KEY)
  let b = unseal(a, key: BOX_KEY)
  let mark = sign(page, key: BOX_KEY)
  call send(text: {sent}) -> sent: Text
  return sent
}}"#
        );
        match Program::parse(&src) {
            Ok(_) => String::new(),
            Err(e) => e.join("\n"),
        }
    };
    for sent in ["a", "b ?? \"\"", "\"{a}\""] {
        let no = said("page", sent);
        assert!(no.contains("untrusted"), "{sent}: {no}");
        assert_eq!(said("q", sent), "", "{sent}");
    }
    // A mark says nothing of what it is the mark of.
    assert_eq!(said("q", "mark"), "");
}

#[test]
fn each_is_a_step_and_names_its_key() {
    let of = |step: &str| {
        refused(&format!(
            "use roles {{ owner }}\nworkflow w(t: Text, n: Int) -> Text {{\n  {step}\n  return t\n}}"
        ))
    };
    for (step, why) in [
        ("let s = seal(t)", "names the variable of the machine that holds the key: `let s = seal(text, key: BOX_KEY)`"),
        ("let s = seal(t, key: \"abc\")", "written without quotes"),
        ("let s = seal(t, key: box)", "`key: box`: a variable of the machine is written in capitals"),
        ("let s = seal(t, key: BOX_KEY).upper", "`seal` is a step of its own"),
        ("say \"{seal(t, key: BOX_KEY)}\"", "`seal(...)` is a step of its own"),
        ("let s = signed(t, key: BOX_KEY)", "signed(text, mark, key: BOX_KEY)"),
        ("let s = sign(t, key: [A_KEY, B_KEY])", "`sign` makes one, with one key"),
        ("let s = seal(n, key: BOX_KEY)", "where a Text is expected"),
        ("let s = encrypt(t, BOX_KEY)", "`let sealed = seal(text, key: BOX_KEY)`"),
        ("let s = hmac(t, BOX_KEY)", "`sign(text, key: BOX_KEY)` makes a mark"),
        ("let s = env(\"BOX_KEY\")", "`sign(text, key: BOX_KEY)`"),
    ] {
        let said = of(step);
        assert!(said.contains(why), "{step}\n{said}\n--- does not say\n{why}");
    }
    // A program's own function of that name is its own.
    Program::parse("fn sign(n: Int) -> Text = if n < 0 { \"-\" } else { \"+\" }\nworkflow w(n: Int) -> Text { return sign(n) }")
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
}
