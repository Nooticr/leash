use super::*;
use serde_json::Value;

thread_local! {
    /// The lowest place of the stack an expression came to.
    pub static STACK: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// A function that calls itself in every place an expression has.
const DEEP: [&str; 34] = [
    "def f: . + (.+1|f); 0|f",
    "def f: (.+1|f) + 1; 0|f",
    "def f: [.+1|f]; 0|f",
    "def f: {a: (.+1|f)}; 0|f",
    "def f: {(.+1|f): 1}; 0|f",
    "def f: \"a\\(.+1|f)\"; 0|f",
    "def f: @json \"a\\(.+1|f)\"; 0|f",
    "def f: (.+1|f), 1; 0|f",
    "def f: ((.+1|f), 1) | .; 0|f",
    "def f: try (.+1|f) catch 1; 0|f",
    "def f: (.+1|f) // 1; 0|f",
    "def f: if (.+1|f) then 1 else 2 end; 0|f",
    "def f: if ((.+1|f), 1) then 1 else 2 end; 0|f",
    "def f: (.+1|f) as $x | $x; 0|f",
    "def f: ((.+1|f), 1) as [$x, {a: $y}] | $x; 0|f",
    "def f: ((.+1|f), 1) as $x | $x; 0|f",
    "def f: . as {(.+1|f): $x} | $x; 0|f",
    "def f: reduce (.+1|f) as $x (0; 1); 0|f",
    "def f: reduce 1 as $x (.; .+1|f); 0|f",
    "def f: foreach 1 as $x (.; .+1|f; .); 0|f",
    "def f: foreach 1 as $x (.; .+1; f); 0|f",
    "def f: [limit(1; .+1|f)]; 0|f",
    "def f: first(.+1|f); 0|f",
    "def f: any(.+1|f; .); 0|f",
    "def f: [.] | map(.+1|f); 0|f",
    "def f: [.] | sort_by(.+1|f); 0|f",
    "def f: [.] | .[0] |= (.+1|f); 0|f",
    "def f: [.] | .[0] += (.[0]+1|f); 0|f",
    "def f: [path(.+1|f)]; 0|f",
    "def f: label $o | (.+1|f), break $o; 0|f",
    "def f: \"1\" | sub(\"1|2\"; f); 1|f",
    "def f($n; $m): f($n, 1; $m, 2) + 1; f(1; 2)",
    "def f(g): f(g|g) + 1; 0|f(.+1)",
    "def f: [while(true; f)]; 0|f",
];

/// What a program gives, played as `.jq_all(…)` plays it.
fn gives(text: &str, input: &str) -> Result<Vec<Value>, String> {
    crate::stackless::start_over();
    let v = Val::from(serde_json::from_str::<Value>(input).expect("an input"));
    match all(text, &v, &[])?.out()? {
        Value::Array(all) => Ok(all),
        other => panic!("{other}"),
    }
}

fn unread(text: &str, names: &[String]) -> Wrong {
    read(text, names)
        .err()
        .unwrap_or_else(|| panic!("{text} is read"))
}

fn fails(text: &str) -> String {
    gives(text, "null").expect_err(text)
}

/// The same value, a number to so many places as two kinds of number agree.
fn alike(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            (a - b).abs() <= 1e-12 * a.abs().max(b.abs())
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| alike(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            let same = |(k, x): (&String, &Value)| b.get(k).is_some_and(|y| alike(x, y));
            a.len() == b.len() && a.iter().all(same)
        }
        _ => a == b,
    }
}

/// `original.jsonl` holds what jq 1.8 gave: the program, its input, the list
/// of the values, and whether it then failed. One that jq cannot read has no
/// list.
#[test]
fn as_the_original() {
    let mut wrong = vec![];
    for line in include_str!("original.jsonl").lines() {
        let said: Vec<Value> = serde_json::from_str(line).expect("a line");
        let (text, input) = (said[0].as_str().unwrap(), said[1].as_str().unwrap());
        let Some(wanted) = said.get(2) else {
            if read(text, &[]).is_ok() {
                wrong.push(format!("{text}: is read"));
            }
            continue;
        };
        let wanted: Value = serde_json::from_str(wanted.as_str().unwrap()).unwrap();
        // One that fails after some values gives none here: they are taken
        // first, and then it.
        let (got, failed) = plays(text, input);
        if !alike(&Value::Array(got.clone()), &wanted) || Value::Bool(failed) != said[3] {
            let got = Value::Array(got);
            wrong.push(format!(
                "{text} of {input}: {got} {failed}, not {wanted} {}",
                said[3]
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Every value a program gives before it ends, and whether it ended failing.
fn plays(text: &str, input: &str) -> (Vec<Value>, bool) {
    crate::stackless::start_over();
    let v = Val::from(serde_json::from_str::<Value>(input).expect("an input"));
    let p = read(text, &[]).unwrap_or_else(|(at, why)| panic!("{text}: {at}: {why}"));
    let go = |deep| {
        let mut out = vec![];
        let play = Play::new(&own().0, deep);
        let done = play.go(&p.says, &Env::new(), At::off(v.clone()), &mut |x| {
            out.push(x.v.out().expect("a value"));
            Ok(())
        });
        assert!(!matches!(done, Err(Stop::Over(_))), "{text}");
        (out, done.as_ref().is_err(), matches!(done, Err(Stop::Deep)))
    };
    let (mut out, mut failed, deeper) = go(play::NEAR);
    if deeper {
        (out, failed, _) = crate::stackless::on_a_large_stack(|| go(play::FAR)).expect("a stack");
    }
    (out, failed)
}

/// What stands on a stack goes no deeper than the room there is, in a build
/// for tests too, where each level takes the most.
#[test]
fn deep() {
    for text in DEEP {
        let p = read(text, &[]).unwrap_or_else(|(at, why)| panic!("{text}: {at}: {why}"));
        for (deep, far, room) in [
            (play::NEAR, false, 900 << 10),
            (play::FAR, true, crate::stackless::SPILL_STACK * 9 / 10),
        ] {
            let go = || {
                crate::stackless::start_over();
                let top = 0usize;
                STACK.with(|s| s.set(usize::MAX));
                let play = Play::new(&own().0, deep);
                let from = At::off(Val::from(0usize));
                let done = play.go(&p.says, &Env::new(), from, &mut |_| Ok(()));
                let ended = matches!(done, Err(Stop::Deep | Stop::Over(_)));
                let lowest = STACK.with(|s| s.get());
                (ended, &top as *const usize as usize - lowest)
            };
            let (ended, took) = match far {
                true => crate::stackless::on_a_large_stack(go).expect("a stack"),
                false => go(),
            };
            assert!(ended, "{text}: goes on without going deeper");
            assert!(took < room, "{text}: {took} bytes of a stack of {room}");
        }
    }
    let said = fails("def f: 1 + f; f");
    assert!(said.contains("more than 10000 deep"), "{said}");
}

/// A function that calls itself last takes no room, however often it does.
#[test]
fn goes_on_without_going_deeper() {
    for text in [
        "def f: if . >= 50000 then . else . + 1 | f end; 0 | f",
        "def f($n): if $n >= 50000 then $n else f($n + 1) end; f(0)",
        "def f(g; $n): if $n >= 50000 then $n else f(g; $n + 1) end; f(.; 0)",
        "def f($n): if $n >= 50000 then n else f($n + 1) end; f(0)",
        "0 | until(. >= 50000; . + 1)",
        "last(range(50001))",
        "reduce range(50000) as $i (0; . + 1)",
        "[limit(50000; repeat(1))] | length",
    ] {
        assert_eq!(
            gives(text, "null").as_deref(),
            Ok(&[Value::from(50_000)][..]),
            "{text}"
        );
    }
}

/// It ends, and says why, before it has taken what the engine has.
#[test]
fn takes_no_more_than_it_may() {
    for (text, why) in [
        ("[repeat(1)]", "`limit steps`"),
        ("last(range(1000000000000))", "`limit steps`"),
        ("def f: f; f", "`limit steps`"),
        ("def f(g): f(g | .); f(.)", "more than 1000000 names"),
        ("path(def f: .[0] | f; f)", "Path too deep"),
        (
            "reduce range(60) as $i (\"ab\"; . + .)",
            "512 million bytes",
        ),
        ("reduce range(60) as $i ([1]; . + .)", "512 million bytes"),
        ("reduce range(100) as $i ([1]; [., .])", "512 million bytes"),
        ("reduce range(2000) as $i (1; [.])", "more than 1000 others"),
        ("\"x\" * 1000000000", "512 million bytes"),
    ] {
        let said = fails(text);
        assert!(said.contains(why), "{text}: {said}");
    }
    let long = "1".to_string() + &" + 1".repeat(6_000);
    assert!(unread(&long, &[]).1.contains("20000"));
    let deep = "[".repeat(600) + &"]".repeat(600);
    assert!(unread(&deep, &[]).1.contains("500"));
}

/// Where it is not the jq of the command, on purpose.
#[test]
fn is_the_language_s_own() {
    for (text, input, wanted) in [
        ("0.1 + 0.2", "null", "0.3"),
        ("1.0 | tostring", "null", "\"1\""),
        ("9007199254740993 + 1", "null", "9007199254740994"),
        ("reverse", "\"abc\"", "\"cba\""),
        ("[match(\"b\").offset]", "\"éb\"", "[1]"),
        ("from_entries", "[{\"key\": 1, \"value\": 2}]", "{\"1\": 2}"),
        ("to_entries | from_entries", "[5]", "{\"0\": 5}"),
        ("toarray", "1", "[1]"),
        ("@base32 | ., @base32d", "\"abc\"", "\"MFRGG===\" \"abc\""),
    ] {
        let wanted: Vec<Value> = serde_json::Deserializer::from_str(wanted)
            .into_iter()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(gives(text, input), Ok(wanted), "{text}");
    }
    for name in [
        "now", "env", "$ENV", "input", "inputs", "debug", "nan", "infinite", "halt",
    ] {
        let said = unread(name, &[]);
        assert!(said.1.contains("is not read here"), "{name}: {said:?}");
    }
}

/// One mistake, and the place of it.
#[test]
fn says_where() {
    for (text, place, why) in [
        (".a | mpa(.b)", 5, "did you mean `map`?"),
        (".a | map(.b", 11, "expected `)`, found its end"),
        ("$leest", 0, "did you mean `least`?"),
        ("map(.a; .b)", 0, "`map` takes 1"),
        ("@jsn", 0, "did you mean `json`?"),
        ("\"a \\(.b | foo)\"", 10, "jq has no function `foo`"),
        ("break $x", 0, "`label $x`"),
        (".a = 1 = 2", 7, "( )"),
        ("", 0, "expected"),
    ] {
        let (at, said) = unread(text, &["least".into()]);
        assert!(at == place && said.contains(why), "{text}: {at}: {said}");
    }
}

#[test]
fn one_value_or_many() {
    let v = Val::from(serde_json::json!({"a": [1, 2]}));
    let given = [("n".to_string(), Val::from(serde_json::json!(1)))];
    let out = |v: Result<Val, String>| v.and_then(|v| v.out());
    assert_eq!(out(one(".a[$n]", &v, &given)), Ok(Value::from(2)));
    assert_eq!(out(one("empty", &v, &[])), Ok(Value::Null));
    assert_eq!(out(one(".b", &v, &[])), Ok(Value::Null));
    let many = out(one(".a[]", &v, &[])).unwrap_err();
    assert!(many.contains("`.jq_all(…)`"), "{many}");
    assert_eq!(out(all(".a[]", &v, &[])), Ok(serde_json::json!([1, 2])));
    assert_eq!(out(all("empty", &v, &[])), Ok(serde_json::json!([])));
    assert_eq!(
        out(all(".a[], error(\"no\")", &v, &[])),
        Err("jq: no".into())
    );
}

/// Plays the lines of a file, `[program, input]`, and writes what each gives
/// beside it: to hold it to the original with programs nobody has written.
#[test]
fn against_a_file() {
    let Ok(file) = std::env::var("LEASH_JQ_TRY") else {
        return;
    };
    let text = std::fs::read_to_string(&file).expect("the file");
    let mut out = String::new();
    for line in text.lines() {
        let both: Vec<String> = serde_json::from_str(line).expect("a line");
        let gives = said(&both[0], &both[1]);
        out.push_str(&serde_json::json!(gives).to_string());
        out.push('\n');
    }
    std::fs::write(format!("{file}.ours"), out).expect("written");
}

/// Every value a program gives, each as JSON, and why it gave no more.
fn said(text: &str, input: &str) -> String {
    crate::stackless::start_over();
    let v = Val::from(serde_json::from_str::<Value>(input).expect("an input"));
    let p = match read(text, &[]) {
        Ok(p) => p,
        Err((at, why)) => return format!("cannot be read, at {at}: {why}"),
    };
    let go = |deep| {
        let mut out = vec![];
        let play = Play::new(&own().0, deep);
        let done = play.go(&p.says, &Env::new(), At::off(v.clone()), &mut |x| {
            out.push(value::json(&x.v));
            Ok(())
        });
        match done {
            Ok(()) => {}
            Err(Stop::Deep) => return Err(()),
            Err(Stop::Fail(v)) => out.push(format!("fails {}", value::json(&v))),
            Err(Stop::Over(why)) => out.push(format!("over {why}")),
            Err(Stop::Break(_) | Stop::Done) => out.push("broke off".into()),
        }
        Ok(out.join(" "))
    };
    match go(play::NEAR) {
        Ok(out) => out,
        Err(()) => crate::stackless::on_a_large_stack(|| go(play::FAR))
            .expect("a stack")
            .expect("room enough"),
    }
}
