//! Patterns, raw texts and the new methods on texts, played as Leash
//! `test` blocks on the real runtime, and the patterns `leash check` refuses.

use leash::Program;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn plays(src: &str) {
    let p = accepted(src);
    let reports = p.test();
    assert!(!reports.is_empty(), "no test block in:\n{src}");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

#[test]
fn patterns_find_capture_replace_and_split() {
    plays(
        r#"
use roles { owner }
workflow main(raw: Text = "Invoice PO-3101 due 2027-03-08, then PO-77 on 2027-04-01") -> Text {
  let ids = raw.find_all(r"PO-(\d+)")
  let whole = raw.find_all(r"PO-\d+")
  let day = raw.capture(r"(\d{4}-\d{2}-\d{2})") ?? "none"
  let none_found = raw.capture(r"ZZ(\d)") ?? "none"
  let groups = raw.captures(r"PO-(\d+) due (\d{4})")
  let flipped = "2027-03-08".replace_all(r"(\d+)-(\d+)-(\d+)", "$3/$2/$1")
  let cut = "a, b;c".split_by(r"[,;] *")
  ensure ids == ["3101", "77"]
  ensure whole == ["PO-3101", "PO-77"]
  ensure day == "2027-03-08"
  ensure none_found == "none"
  ensure groups == ["3101", "2027"]
  ensure raw.captures(r"nothing (here)") == []
  ensure flipped == "08/03/2027"
  ensure cut == ["a", "b", "c"]
  ensure raw.matches(r"(?i)^invoice")
  ensure !raw.matches(r"^PO")
  return "ok"
}
test "patterns" {
  run main() as owner
  expect done
  expect result == "ok"
}
"#,
    );
}

#[test]
fn a_raw_text_keeps_its_backslashes_and_braces() {
    plays(
        r#"
use roles { owner }
workflow main(n: Int = 4) -> Text {
  ensure r"\d{4}".len == 5
  ensure r"{n}" != "{n}"
  ensure "{n}" == "4"
  ensure r"""
    a {b}
    c\d
    """ == "a \{b\}\nc\\d"
  return "ok"
}
test "raw" {
  run main() as owner
  expect result == "ok"
}
"#,
    );
}

#[test]
fn pieces_widths_and_encodings() {
    plays(
        r#"
use roles { owner }
workflow main() -> Text {
  ensure "Leash".slice(2, 3) == "eas"
  ensure "Leash".slice(4, 10) == "sh"
  ensure "héllo".first_chars(2) == "hé"
  ensure "héllo".last_chars(3) == "llo"
  ensure "7".pad_start(3, "0") == "007"
  ensure "ab".pad_end(4, ".") == "ab.."
  ensure "hello world".shortened(8) == "hello w…"
  ensure "short".shortened(8) == "short"
  ensure "leash".capitalized == "Leash"
  ensure "a\nb\nc".line_count == 3
  ensure "abc".sha256 == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
  ensure "héllo".to_base64 == "aMOpbGxv"
  ensure ("aMOpbGxv".from_base64 ?? "") == "héllo"
  ensure "%%%".from_base64 == none
  ensure "a b&c/é".url_encoded == "a%20b%26c%2F%C3%A9"
  ensure ("a+b%26c%2F%C3%A9".url_decoded ?? "") == "a b&c/é"
  ensure "%zz".url_decoded == none
  return "ok"
}
test "pieces" {
  run main() as owner
  expect result == "ok"
}
"#,
    );
}

#[test]
fn a_pattern_written_in_the_program_is_read_by_the_compiler() {
    refused(
        r#"
use roles { owner }
workflow main(t: Text = "x") -> Bool {
  return t.matches(r"(unclosed")
}
"#,
        "cannot be read: unclosed group",
    );
    refused(
        r#"
use roles { owner }
workflow main(t: Text = "x") -> Bool {
  return t.matches(r"(a)\1")
}
"#,
        "cannot be read",
    );
}

/// Patterns as they are published: a host name's label is counted up to 63.
#[test]
fn a_pattern_that_counts_long_parts_is_read() {
    plays(
        r#"
use roles { owner }
fn host(t: Text) -> Bool {
  t.matches(r"^[\w](?:[\w-]{0,61}[\w])?(?:\.[\w](?:[\w-]{0,61}[\w])?)*$")
}
workflow main() -> Text { return "{host("a-b.example.com")} {host("-a.example")}" }
test "hosts" { run main() as owner  expect result == "true false" }
"#,
    );
}

#[test]
fn a_pattern_from_a_value_that_cannot_be_read_stops_the_run() {
    plays(
        r#"
use roles { owner }
workflow main(p: Text = "(oops") -> Bool {
  on fail { retry 0 then notify owner "x" then abort }
  return "x".matches(p)
}
test "bad pattern" {
  run main() as owner
  expect failed
}
"#,
    );
}

#[test]
fn a_pad_takes_one_character_and_a_slice_counts_from_one() {
    plays(
        r#"
use roles { owner }
workflow main(fill: Text = "ab", from: Int = 0) -> Text {
  on fail { retry 0 then notify owner "x" then abort }
  return "x".pad_start(3, fill)
}
test "pad" {
  run main() as owner
  expect failed
}
"#,
    );
}

#[test]
fn lists_as_sets_windows_slices_and_averages() {
    plays(
        r#"
use roles { owner }
workflow main() -> Text {
  let a = ["a", "b", "c", "b"]
  let b = ["b", "c", "d"]
  ensure a.intersect(b) == ["b", "c"]
  ensure a.minus(b) == ["a"]
  ensure a.union(b) == ["a", "b", "c", "d"]
  ensure [1, 2, 3].windows(2) == [[1, 2], [2, 3]]
  ensure [1].windows(2) == []
  ensure [10, 20, 30, 40].slice(2, 2) == [20, 30]
  ensure ([1, 2].average ?? 0) == 2
  ensure ([1, 2, 4].average ?? 0) == 2
  ensure ([-1, -2].average ?? 0) == -2
  let none_yet: List<Int> = []
  ensure none_yet.average == none
  return "ok"
}
test "sets" {
  run main() as owner
  expect result == "ok"
}
"#,
    );
    refused(
        r#"
use roles { owner }
workflow main() -> Bool {
  return ["a"].intersect([1]).is_empty
}
"#,
        "",
    );
}

#[test]
fn a_moment_is_no_day() {
    for (e, why) in [
        (
            r#""2027-03-05T21:30:00Z".formatted("D MMMM")"#,
            r#"which is a moment: ask it for the day it is somewhere first, `.day_in("Europe/Paris").formatted(...)`"#,
        ),
        (
            r#""2027-03-05".formatted("D MMMM HH:mm")"#,
            "a date has no hour. The hour of a moment is its `.time_in(",
        ),
    ] {
        let p = accepted(&format!(
            "use roles {{ owner }}\nmain() -> Text {{ return {e} }}\n"
        ));
        let r = leash::Engine::live(&p)
            .run(
                None,
                &serde_json::json!({}),
                &serde_json::json!({}),
                "owner",
            )
            .unwrap();
        assert!(
            format!("{:?}", r.outcome)
                .replace("\\\"", "\"")
                .contains(why),
            "{:?}",
            r.outcome
        );
    }
}

#[test]
fn dates_by_months_working_days_and_moments_in_a_zone() {
    plays(
        r#"
use roles { owner }
type Report { year: Int, due: Text }
workflow main(day: Text = "2027-03-05", at: Text = "2027-01-01T23:30:00Z") -> Text {
  let r = Report { year: 1999, due: day.add_workdays(10) }
  ensure r.year == 1999
  ensure r.due == "2027-03-19"
  ensure day.workdays_until(r.due) == 10
  ensure "2027-01-31".add_months(1) == "2027-02-28"
  ensure "2028-02-29".add_years(1) == "2029-02-28"
  ensure "2027-03-06".is_weekend
  ensure day.month_start == "2027-03-01" && day.month_end == "2027-03-31"
  ensure day.week_start == "2027-03-01"
  ensure day.year_of == 2027 && day.month_of == 3 && day.day_of == 5
  ensure "2027-01-01".iso_week == 53
  ensure day.formatted("dddd D MMMM YYYY") == "Friday 5 March 2027"
  ensure at.is_moment && !day.is_moment
  ensure at.add_hours(2) == "2027-01-02T01:30:00Z"
  ensure at.minutes_until(at.add_minutes(90)) == 90
  ensure at.day_in("Europe/Paris") == "2027-01-02"
  ensure at.time_in("Europe/Paris") == "00:30"
  return "ok"
}
test "dates" {
  run main() as owner
  expect done
  expect result == "ok"
}
"#,
    );
}
