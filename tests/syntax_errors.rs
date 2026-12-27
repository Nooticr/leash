//! A run of the compiler says every syntax error of a program, each once, and
//! none that is there only because of another.

use leash::lexer::lex;
use leash::parser::parse_whole;
use std::path::{Path, PathBuf};

fn programs() -> Vec<(PathBuf, String)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "leash") {
                out.push(p);
            }
        }
    }
    let mut files = vec![];
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples"),
        &mut files,
    );
    files.sort();
    files
        .into_iter()
        .filter_map(|p| {
            let src = std::fs::read_to_string(&p).ok()?;
            parse_whole(&src, 0, None).is_ok().then_some((p, src))
        })
        .collect()
}

/// Numbers that look drawn at random, and are the same in every run.
struct Draw(u64);

impl Draw {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// A stretch of a source and what is written there instead.
struct Edit {
    line: usize,
    what: String,
    from: usize,
    to: usize,
    with: String,
}

impl Edit {
    fn made(&self, src: &str) -> String {
        format!("{}{}{}", &src[..self.from], self.with, &src[self.to..])
    }
}

/// One token left out, written twice, or changed over with the next.
fn mistake(src: &str, draw: &mut Draw) -> Option<Edit> {
    let toks = lex(src).ok()?;
    let i = draw.below(toks.len().saturating_sub(2));
    let (a, b) = (&toks[i], &toks[i + 1]);
    let (x, y) = (&src[a.start..a.end], &src[b.start..b.end]);
    let (what, to, with) = match draw.below(3) {
        0 => (format!("without `{x}`"), a.end, String::new()),
        1 => (format!("`{x}` twice"), a.end, format!("{x} {x}")),
        _ => (
            format!("`{x}` and `{y}` changed over"),
            b.end,
            format!("{y}{}{x}", &src[a.end..b.start]),
        ),
    };
    Some(Edit {
        line: a.line,
        what,
        from: a.start,
        to,
        with,
    })
}

#[test]
fn one_mistake_is_one_error() {
    let programs = programs();
    let mut draw = Draw(0x9E37_79B9_7F4A_7C15);
    let (mut wrong, mut more) = (0, vec![]);
    for _ in 0..40 {
        for (p, src) in &programs {
            let Some(edit) = mistake(src, &mut draw) else {
                continue;
            };
            if let Err(errors) = parse_whole(&edit.made(src), 0, None) {
                assert!(!errors.is_empty());
                wrong += 1;
                if errors.len() > 1 {
                    more.push(format!(
                        "{}, line {} {}:\n    {}",
                        p.strip_prefix(env!("CARGO_MANIFEST_DIR"))
                            .unwrap()
                            .display(),
                        edit.line,
                        edit.what,
                        errors.join("\n    ")
                    ));
                }
            }
        }
    }
    // Two words changed over from one line to the next are two lines that are
    // wrong: a few of these are.
    assert!(wrong > 2000, "{wrong}");
    assert!(
        more.len() * 100 <= wrong,
        "{} of {wrong} say more than one:\n{}",
        more.len(),
        more.join("\n")
    );
}

/// Two mistakes far from one another are both said, each as it is alone. In
/// one declaration they need not be: a block whose first line cannot be read
/// is not looked into.
#[test]
fn each_of_two_mistakes_is_said() {
    let programs = programs();
    let mut draw = Draw(0xD1B5_4A32_D192_ED03);
    let (mut pairs, mut missed) = (0, vec![]);
    for _ in 0..15 {
        for (p, src) in programs.iter().filter(|(_, s)| s.lines().count() > 60) {
            let lines = src.lines().count();
            // A mistake in some of the lines, and what is said of it alone.
            let mut within = |from: usize, to: usize| {
                (0..30).find_map(|_| {
                    let edit = mistake(src, &mut draw)?;
                    if edit.line <= from || edit.line > to {
                        return None;
                    }
                    let said = parse_whole(&edit.made(src), 0, None).err()?;
                    (said.len() == 1).then_some((edit, said))
                })
            };
            let (Some((high, first)), Some((low, last))) =
                (within(0, lines / 3), within(2 * lines / 3, lines))
            else {
                continue;
            };
            let said = parse_whole(&high.made(&low.made(src)), 0, None).unwrap_err();
            pairs += 1;
            if said != [first.clone(), last.clone()].concat() {
                missed.push(format!(
                    "{}, line {} {}, line {} {}:\n    {}",
                    p.strip_prefix(env!("CARGO_MANIFEST_DIR"))
                        .unwrap()
                        .display(),
                    high.line,
                    high.what,
                    low.line,
                    low.what,
                    said.join("\n    ")
                ));
            }
        }
    }
    assert!(pairs > 300, "{pairs}");
    assert!(
        missed.len() * 100 <= pairs * 5,
        "{} of {pairs} are not both said:\n{}",
        missed.len(),
        missed.join("\n")
    );
}

/// The errors of a program, by file and line, as `leash check` says them.
fn said(files: &[(&str, &str)]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!(
        "leash-syntax-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let report = leash::analyze::analyze(dir.to_str().unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
    report
        .diagnostics
        .iter()
        .map(|d| {
            let file = Path::new(&d.file).file_name().unwrap().to_string_lossy();
            format!("{file}:{}:{}: {}", d.line, d.column, d.message)
        })
        .collect()
}

const MANY: &str = r#"
agent helper {
  provider http
  url: "http://x.invalid"
}

type Lead {
  name: Text
  size:
  note: Text?
}

fn score(n: Int) -> Int {
  let x = n +
  x * 2
}

workflow draft(topic: Text) -> Text {
  agent: helper
  let a = 1
  a = 2
  try {
    say "x"
  }
  let b = [1, 2
  say "{b}"
  while a < 3 {
    say "no"
  }
  if a > 2 {
    say "{a +}"
  } else {
    say "small"
  }
  return "done"
}

const LIMIT = 3

main {
  say 'hello'
  x = draft("a");
  return x
}
"#;

#[test]
fn a_program_with_many_mistakes_has_them_all_said_at_their_places() {
    let said = said(&[
        ("main.leash", MANY),
        ("more.leash", "fn two() -> Int = = 2\n"),
    ]);
    let expected = [
        ("main.leash:3:12", "expected `:`, found `http`"),
        ("main.leash:10:7", "(line 9 seems to lack its end)"),
        ("main.leash:16:1", "an `fn` ends on the value it gives"),
        ("main.leash:21:3", "`a = ...` is no step"),
        (
            "main.leash:22:3",
            "a `try` is followed by what is done when one of its steps fails",
        ),
        ("main.leash:26:3", "the `[` of line 25 is still open"),
        ("main.leash:27:3", "there is no `while`"),
        ("main.leash:31:14", "expected a value"),
        ("main.leash:38:1", "there is no `const`"),
        ("main.leash:41:7", "unexpected character `'`"),
        ("main.leash:42:17", "unexpected character `;`"),
        ("more.leash:1:19", "no third `=`"),
    ];
    assert_eq!(said.len(), expected.len(), "{said:#?}");
    for ((at, why), said) in expected.iter().zip(&said) {
        assert!(said.starts_with(&format!("{at}: ")), "{at}: {said}");
        assert!(said.contains(why), "{at}: `{why}` is not in: {said}");
    }
}

/// A text that is no program is refused soon, and not said a thousand times.
#[test]
fn a_text_that_is_no_program_is_refused_soon() {
    let prose =
        "Dear all, the meeting is moved (again) to Friday. \"Why?\" you ask {well}.\n".repeat(4000);
    let began = std::time::Instant::now();
    let errors = parse_whole(&prose, 0, None).unwrap_err();
    assert!((1..=50).contains(&errors.len()), "{}", errors.len());
    assert!(began.elapsed().as_secs() < 60, "{:?}", began.elapsed());
}

/// A program nested deeper than there is room for is refused, where it is too
/// deep, with what to do: it does not end the process that reads it.
#[test]
fn a_program_too_deep_is_refused_and_never_a_crash() {
    let value = |v: String| format!("main() -> Text {{\n  let x = {v}\n  return \"read\"\n}}\n");
    let blocks = |open: &str, shut: &str, n: usize| {
        format!(
            "main() -> Text {{\n{}say \"in\"\n{}return \"read\"\n}}\n",
            format!("{open}\n").repeat(n),
            format!("{shut}\n").repeat(n)
        )
    };
    let (a_value, a_block) = ("a value goes no deeper than this", "blocks go 100 deep");
    type Written<'a> = Box<dyn Fn(usize) -> String + 'a>;
    let shapes: Vec<(&str, usize, &str, Written)> = vec![
        (
            "brackets",
            190,
            a_value,
            Box::new(|n| value("(".repeat(n) + "1" + &")".repeat(n))),
        ),
        (
            "lists",
            190,
            a_value,
            Box::new(|n| value("[".repeat(n) + "1" + &"]".repeat(n))),
        ),
        (
            "a sum",
            390,
            a_value,
            Box::new(|n| value(vec!["1"; n].join(" + "))),
        ),
        (
            "a sum of sums",
            18,
            a_value,
            Box::new(|n| {
                let row = vec!["1"; n].join(" + ");
                value((0..n).fold("1".to_string(), |v, _| format!("({v}) + {row}")))
            }),
        ),
        (
            "methods",
            390,
            a_value,
            Box::new(|n| value("\"a\"".to_string() + &".trim".repeat(n))),
        ),
        (
            "texts in texts",
            190,
            a_value,
            Box::new(|n| value("\"{".repeat(n) + "1" + &"}\"".repeat(n))),
        ),
        (
            "choices",
            190,
            a_value,
            Box::new(|n| value("if 1 == 2 { 1 } else ".repeat(n) + "{ 2 }")),
        ),
        (
            "blocks",
            95,
            a_block,
            Box::new(|n| blocks("if true {", "}", n)),
        ),
    ];
    let dir = std::env::temp_dir().join(format!("leash-deep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let leash = |command: &str, src: &str| {
        let path = dir.join("main.leash");
        std::fs::write(&path, src).unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
            .arg(command)
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        (
            out.status.code(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    };
    for (name, room, why, written) in &shapes {
        let (code, said) = leash("run", &written(*room));
        assert_eq!(code, Some(0), "{name}, {room} deep: {said}");
        assert!(said.contains("read"), "{name}: {said}");
        for n in [room * 2 + 30, room * 10] {
            let (code, said) = leash("check", &written(n));
            assert_eq!(code, Some(1), "{name}, {n} deep: {said}");
            assert!(said.contains(why), "{name}, {n} deep: {said}");
            // The line is shown around the place, not whole.
            assert!(said.len() < 4_000, "{name}, {n} deep: {} bytes", said.len());
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What a swapped `}` leaves behind it on its line is not a second mistake;
/// one further on is.
#[test]
fn a_bracket_changed_over_with_the_next_word_is_one_error() {
    let src =
        "main() -> Text {\n  return \"a\"\n\ntest } \"one\" {\n  run main()\n  expect done\n}\n";
    let said = parse_whole(src, 0, None).err().unwrap();
    assert_eq!(said.len(), 1, "{said:?}");
    let two = format!("{src}\ntest \"two\" {{\n  run main()\n  exect done\n}}\n");
    let said = parse_whole(&two, 0, None).err().unwrap();
    assert_eq!(said.len(), 2, "{said:?}");
}
