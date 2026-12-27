//! Every way a value can travel, held to what it carries.
//!
//! A record with one field marked untrusted (`Hit.markdown`) and one that is
//! not (`Hit.url`) goes through each form of the language: a method, a list, a
//! map, a tuple, a shape of an `enum`, a type or an `fn` for any type, a loop,
//! what a step gives. Whatever may hold the marked text must be kept from a
//! tool that acts; what cannot hold it must not be, or programs would learn to
//! write `.vouch` without looking.

use leash::Program;

const FRAME: &str = r#"use roles { owner }
type Hit { url: Text, markdown: Text untrusted }
type Two<A, B> { a: A, b: B }
fn safe(h: Hit) -> Hit = h.vouch("cleaned")
fn two<A, B>(a: A, b: B) -> Two<A, B> = Two { a: a, b: b }
fn raw(h: Hit) -> Json = h
fn any(j: Json) -> Json = j
type Sent { body: Json, all: List<Json> }
enum Maybe<T> { Has(value: T)  Hasnt }
type Bag { hits: List<Hit>, name: Text }
enum Found { Page(hit: Hit)  Nothing }
impl Hit { fn brief(self) -> Text = self.markdown  fn link(self) -> Text = self.url }
fn same<T>(x: T) -> T = x
fn top<T>(xs: List<T>) -> T? = xs.first
api web {
  url: "https://w.example"
  tool browse(q: Text) -> List<Hit> reads post "/browse" "Search the web."
  tool one(q: Text) -> Hit reads post "/one" "Read one page."
  tool many(q: Text) -> Map<Text, Hit> reads post "/many" "Read pages by name."
  tool count(n: Int) -> Text once post "/count" "Write a number."
  tool send(text: Text) -> Text once post "/mail" "Write to every customer."
}
"#;

/// Values that may hold the marked text.
const HOLDS: [&str; 122] = [
    r#"any(Map { "a": 1, "b": h }).to_json"#,
    // A `Json` says nothing of the fields of what it was made from.
    r#"raw(h).to_json"#,
    r#"any(h).to_json"#,
    r#""{any(h)}""#,
    r#"any(hits).to_json"#,
    r#"any(m).to_json"#,
    r#"any({ a: h }).to_json"#,
    r#"any({ a: [1, h] }).to_json"#,
    r#"any([h, 1]).to_json"#,
    r#"any([1, h, any(q)]).at("2.markdown")?.text ?? """#,
    r#"any(h).at("markdown")?.text ?? """#,
    r#"any(h).get("url")?.text ?? """#,
    r#"any(q).with("a", h).to_json"#,
    r#"any(h).without("url").to_json"#,
    r#"any(q).with("a", h.markdown).at("a")?.text ?? """#,
    r#"any(m).keys.join("")"#,
    r#"any(hits).items.map(x => x.to_json).join("")"#,
    r#"Sent { body: h, all: [] }.to_json"#,
    r#"Sent { body: h, all: [] }.body.to_json"#,
    r#"Sent { body: q, all: [q, h] }.all.map(x => x.to_json).join("")"#,
    r#"(if q == "" { any(q) } else { h }).to_json"#,
    r#"(match q { "a" => h  _ => any(q) }).to_json"#,
    r#"(any(q).at("a") ?? h).to_json"#,
    r#"[any(q), h].to_json"#,
    r#"Hit.from_json(any(h)).markdown"#,
    r#"(hits + [h]).at(1).markdown"#,
    r#""{hits + [h]}""#,
    r#"([] + hits).to_json"#,
    r#"(hits + hits).map(x => x.markdown).join("")"#,
    r#"(match Has(two(h.url, h)) { Has(x) => x.b.markdown  Hasnt => "" })"#,
    r#"two(h.url, two(q, h)).b.b.markdown"#,
    r#""{two(h.url, two(q, h)).b}""#,
    r#"two(h.url, h).b.to_json"#,
    r#"two(h.url, h).to_json"#,
    r#"two(h.url, h.markdown).b"#,
    r#"same(h).to_json"#,
    r#"top(hits)?.to_json ?? """#,
    r#"same(h).markdown"#,
    r#"(h.url, h.markdown).1"#,
    r#""{(h, 1)}""#,
    r#"hits.map(x => (x.url, x.markdown)).map((u, m) => m).join("")"#,
    r#"json_at(h.markdown, "a") ?? """#,
    r#"h.markdown.first_words(3)"#,
    r#""{[h.vouch("a"), h]}""#,
    r#"[h.vouch("a"), h].to_json"#,
    r#"(hits.first ?? h).to_json"#,
    r#"(hits.first ?? h.vouch("x")).to_json"#,
    r#"m.map_values(x => x.markdown).values.join("")"#,
    r#"m.entries.map((k, v) => v.markdown).join("")"#,
    r#"m.entries.to_json"#,
    r#"hits.group_by(x => x.url).to_json"#,
    r#""{hits.group_by(x => x.url).map((k, v) => v).flatten}""#,
    r#"hits.group_by(x => x.url).map((k, v) => v).flatten.map(x => x.markdown).join("")"#,
    r#""{hits.partition(x => x.url == q)}""#,
    r#"hits.partition(x => x.url == q).0.to_json"#,
    r#"hits.zip([1, 2]).to_json"#,
    r#"hits.zip([1, 2]).map((x, n) => x.markdown).join("")"#,
    r#"hits.flat_map(x => [x.markdown]).join("")"#,
    r#"hits.filter_map(x => x.markdown.to_date).join("")"#,
    r#"(match Page(hit: h) { Page(x) => x.markdown  Nothing => "" })"#,
    r#""{Page(hit: h)}""#,
    r#"hits.to_map(x => x.url).to_json"#,
    r#"hits.sort_by(x => x.url).first?.to_json ?? """#,
    r#"hits.take(2).to_json"#,
    r#"hits.skip(1).to_json"#,
    r#"m.with("z", h).to_json"#,
    r#"m.without("z").to_json"#,
    r#"(if q == "" { h.vouch("a") } else { h }).to_json"#,
    r#"(if q == "" { h.vouch("a") } else { h }).markdown"#,
    r#"m.get("a")?.markdown ?? """#,
    r#"m.get("a")?.to_json ?? """#,
    r#"hits.at(1).to_json"#,
    r#"[].union(hits).to_json"#,
    r#"hits.enumerate.map((i, x) => x.markdown).join("")"#,
    r#"hits.to_json"#,
    r#"hits.first?.to_text ?? """#,
    r#""{hits.first}""#,
    r#"hits.last?.to_json ?? """#,
    r#""{hits.reverse}""#,
    r#"hits.map(x => x.to_json).join("")"#,
    r#"h.to_json"#,
    r#"h.to_text"#,
    r#""{h}""#,
    r#"h.markdown.upper"#,
    r#"h.markdown.trim"#,
    r#"h.markdown.lines.join("")"#,
    r#"h.markdown.lines.first ?? """#,
    r#""{hits.unique}""#,
    r#""{hits.enumerate}""#,
    r#""{hits.chunks(2)}""#,
    r#""{hits.chunks(2).flatten}""#,
    r#""{hits.slice(1, 1)}""#,
    r#""{m}""#,
    r#"m.to_json"#,
    r#""{m.values}""#,
    r#"m.values.map(x => x.markdown).join("")"#,
    r#"m.values.map(x => x.to_json).join("")"#,
    r#""{m.get("a")}""#,
    r#"h.brief()"#,
    r#"hits.map(x => x.brief()).join("")"#,
    r#"[h].to_json"#,
    r#"[h, h].first?.to_json ?? """#,
    r#"(Bag { hits: hits, name: "x" }).to_json"#,
    r#"Bag { hits: hits, name: "x" }.to_json"#,
    r#""{Bag { hits: hits, name: "x" }.hits.first}""#,
    r#"[hits, hits].flatten.map(x => x.markdown).join("")"#,
    r#"[hits, hits].flatten.first?.to_json ?? """#,
    r#"hits.map(x => [x]).flatten.map(y => y.markdown).join("")"#,
    r#"(h.markdown.to_date ?? "")"#,
    r#"h.markdown.digits"#,
    r#"h.markdown.first_chars(9)"#,
    r#"(hits.map(x => x.markdown).first ?? "")"#,
    r#"(hits.map(x => x.markdown).last ?? "")"#,
    r#"hits.map(x => x.markdown).reverse.join("")"#,
    r#"(match Page(h) { Page(x) => x.to_json  Nothing => "" })"#,
    r#""{Page(h)}""#,
    r#""{hits.map(x => (x.url, x.markdown)).first}""#,
    r#"hits.windows(2).to_json"#,
    r#"hits.minus([]).to_json"#,
    r#"hits.union([]).to_json"#,
    r#"hits.sort_by(x => x.url).to_json"#,
    r#"hits.filter(x => x.url != "").to_json"#,
];

/// Values that cannot.
const CANNOT: [&str; 52] = [
    r#"any(h.url).to_json"#,
    r#"any(q).with("a", h.url).to_json"#,
    r#"any({ a: [1, h.url] }).to_json"#,
    r#"any(h).kind"#,
    r#""{any(h).len}""#,
    r#""{any(h).bool ?? false}""#,
    r#"any(h).vouch("read").to_json"#,
    r#"Sent { body: h.url, all: [h.url] }.to_json"#,
    r#"(if q == "" { any(q) } else { h.url }).to_json"#,
    r#"[any(q), h.url].to_json"#,
    r#"(hits + [h]).at(1).url"#,
    r#"([h] + hits + []).map(x => x.url).join("")"#,
    r#"([] + hits).first?.url ?? """#,
    r#"(match Has(two(h.url, h)) { Has(x) => x.a  Hasnt => "" })"#,
    r#"two(h.url, two(q, h)).b.b.url"#,
    r#"safe(h).to_json"#,
    r#"two(h.url, h).a"#,
    r#"two(h.url, h).b.url"#,
    r#"hits.partition(x => x.url == q).0.map(x => x.url).join("")"#,
    r#"h.link()"#,
    r#"same(h).url"#,
    r#"top(hits)?.url ?? """#,
    r#"(h.url, h.markdown).0"#,
    r#"hits.map(x => (x.url, x.markdown)).map((u, m) => u).join("")"#,
    r#"json_at(h.url, "a") ?? """#,
    r#"h.vouch("ok").to_json.upper"#,
    r#"(hits.first ?? h).url"#,
    r#"m.map_values(x => x.url).values.join("")"#,
    r#"hits.group_by(x => x.url).map((k, v) => k).join("")"#,
    r#"(match Page(hit: h) { Page(x) => x.url  Nothing => "" })"#,
    r#"(match Page(h) { Page(x) => x.url  Nothing => "" })"#,
    r#"m.get("a")?.url ?? """#,
    r#"hits.at(1).url"#,
    r#"hits.enumerate.map((i, x) => x.url).join("")"#,
    r#"h.url"#,
    r#"hits.map(x => x.url).join(" ")"#,
    r#"hits.first?.url ?? """#,
    r#""{hits.len}""#,
    r#""{m.len}""#,
    r#"m.values.map(x => x.url).join("")"#,
    r#"hits.reverse.map(x => x.url).join("")"#,
    r#"hits.unique.map(x => x.url).join("")"#,
    r#"hits.chunks(2).flatten.map(x => x.url).join("")"#,
    r#"hits.enumerate.map(p => "x").join("")"#,
    r#"[hits, hits].flatten.map(x => x.url).join("")"#,
    r#"h.vouch("read by hand").to_json"#,
    r#"hits.map(x => x.url).first ?? """#,
    r#"(if h.markdown.is_blank { "empty" } else { "full" })"#,
    r#"h.markdown.vouch("ok").upper"#,
    r#"hits.slice(1, 1).map(x => x.url).join("")"#,
    r#"Bag { hits: hits, name: "x" }.name"#,
    r#"m.keys.join("")"#,
];

/// Steps after which a tool that acts is given it.
const STEPS_HOLD: [&str; 19] = [
    r#"let k: Json = h
  call send(text: k.to_json) -> r: Text"#,
    r#"let k: Json = [1, h]
  call send(text: k.to_json) -> r: Text"#,
    r#"let k: List<Json> = hits
  call send(text: k.map(x => x.to_json).join("")) -> r: Text"#,
    r#"k = for x in hits { if x.url == q { yield any(q) } else { yield x } }
  call send(text: k.to_json) -> r: Text"#,
    r#"for (k, v) in m { call send(text: v.markdown) -> z: Text }
  let r = "x""#,
    r#"for (k, v) in m { call send(text: "{v}") -> z: Text }
  let r = "x""#,
    r#"for (k, g) in hits.group_by(x => x.url) { call send(text: g.to_json) -> z: Text }
  let r = "x""#,
    r#"for x in hits { call send(text: "{x}") -> z: Text }
  let r = "x""#,
    r#"for (i, x) in hits.enumerate { call send(text: "{x}") -> z: Text }
  let r = "x""#,
    r#"for (i, x) in hits.enumerate { call send(text: x.to_json) -> z: Text }
  let r = "x""#,
    r#"k = for x in hits { yield x }
  call send(text: k.to_json) -> r: Text"#,
    r#"k = for x in hits { yield x.to_json }
  call send(text: k.join("")) -> r: Text"#,
    r#"k = if q == "" { yield h.vouch("a") } else { yield h }
  call send(text: "{k}") -> r: Text"#,
    r#"k = if q == "" { yield h.vouch("a") } else { yield h }
  call send(text: k.to_json) -> r: Text"#,
    r#"let k = h
  call send(text: k.to_json) -> r: Text"#,
    r#"let (a, b) = (h.url, h.markdown)
  call send(text: b) -> r: Text"#,
    r#"let (a, b) = hits.partition(x => x.url == q)
  call send(text: a.to_json) -> r: Text"#,
    r#"k = repeat until round > 1 { yield h }
  call send(text: "{k}") -> r: Text"#,
    r#"k = race { yield h } or { yield h }
  call send(text: "{k}") -> r: Text"#,
];

/// Steps after which it is not.
const STEPS_CANNOT: [&str; 8] = [
    r#"let k: Json = h.url
  call send(text: k.to_json) -> r: Text"#,
    r#"for (k, v) in m { call send(text: v.url) -> z: Text }
  let r = "x""#,
    r#"for (k, v) in m { call send(text: k) -> z: Text }
  let r = "x""#,
    r#"for (k, g) in hits.group_by(x => x.url) { call send(text: k) -> z: Text }
  let r = "x""#,
    r#"for (i, x) in hits.enumerate { call count(n: i) -> z: Text }
  let r = "x""#,
    r#"for (i, x) in hits.enumerate { call send(text: x.url) -> z: Text }
  let r = "x""#,
    r#"let (a, b) = (h.url, h.markdown)
  call send(text: a) -> r: Text"#,
    r#"let (a, b) = hits.partition(x => x.url == q)
  call count(n: a.len) -> r: Text"#,
];

fn program(steps: &str) -> String {
    format!(
        "{FRAME}\nmain(q: Text = \"kettles\") {{\n  call browse(q: q) -> hits: List<Hit>\n  call one(q: q) -> h: Hit\n  call many(q: q) -> m: Map<Text, Hit>\n  {steps}\n  return r\n}}\n"
    )
}

/// What `leash check` says of each, against what it should say.
fn held(list: &[&str], as_steps: bool, refused: bool) {
    let mut wrong = vec![];
    for one in list {
        let steps = match as_steps {
            true => one.to_string(),
            false => format!("call send(text: {one}) -> r: Text"),
        };
        let said = match Program::parse(&program(&steps)) {
            Ok(_) => "accepted".to_string(),
            Err(e) if e.iter().all(|e| e.contains("is untrusted text")) => "refused".into(),
            Err(e) => e.join("; "),
        };
        if said != if refused { "refused" } else { "accepted" } {
            wrong.push(format!("{one}\n    {said}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} are not {}:\n{}",
        wrong.len(),
        list.len(),
        if refused { "refused" } else { "accepted" },
        wrong.join("\n")
    );
}

#[test]
fn what_may_hold_untrusted_text_is_kept_from_a_tool_that_acts() {
    held(&HOLDS, false, true);
}

#[test]
fn what_cannot_hold_it_is_not() {
    held(&CANNOT, false, false);
}

#[test]
fn a_step_gives_on_what_it_was_given() {
    held(&STEPS_HOLD, true, true);
    held(&STEPS_CANNOT, true, false);
}

/// What a workflow is given and gives as a `Json` is what it was made from.
#[test]
fn a_run_gives_on_what_its_json_was_made_from() {
    let of = |given: &str, back: &str| {
        format!(
            r#"{FRAME}
workflow echo(j: Json) -> Json {{
  call one(q: "a") -> h: Hit
  return {back}
}}
main(q: Text = "kettles") {{
  call one(q: q) -> h: Hit
  run echo({given}) -> back
  call send(text: back.to_json) -> r: Text
  return r
}}
"#
        )
    };
    for (given, back, kept) in [
        ("q", "j", false),
        ("h.url", "j", false),
        ("q", "h.url", false),
        ("h", "j", true),
        ("q", "h", true),
        ("q", "[1, h]", true),
    ] {
        let said = Program::parse(&of(given, back)).err().unwrap_or_default();
        assert_eq!(
            said.iter().any(|e| e.contains("is untrusted text")),
            kept,
            "{given} {back}: {said:?}"
        );
        assert!(kept || said.is_empty(), "{given} {back}: {said:?}");
    }
}

/// A value kept for a later run may hold untrusted text where its type says
/// so, and nowhere else.
#[test]
fn what_is_kept_says_itself_which_of_its_fields_are_untrusted() {
    let of = |kept: &str, note: &str| {
        format!(
            r#"use roles {{ owner }}
agent a {{ provider: http  url: "http://agent.invalid" }}
type Note {{ day: Text, text: Text untrusted }}
type Page {{ name: Text, notes: List<Note> }}
type Kept {{ user: Text, facts: List<Note>, page: Page? }}
memory known: Kept by user
notes desk {{ last: List<Note> = [], page: Page? = none, words: Text = "" }}
main(user: Text = "ana", said: Text untrusted = "hello") -> Text {{
  agent: a
  task consolidate -> out: Text {{
    goal: "Say hello"
    reads: [known(user)]
    remembers: known(user) {{ {kept} }}
    ensure out != ""
  }}
  note {note}
  return "x"
}}
"#
        )
    };
    let fine = [
        "facts: known.facts",
        "facts: known.facts + [Note { day: \"{today}\", text: said }]",
        "facts: known.facts.filter(n => n.text != \"\")",
        "facts: [], page: Page { name: user, notes: known.facts }",
        "page: known.page",
    ];
    for kept in fine {
        accepted(&of(
            kept,
            "desk.last = [Note { day: \"{today}\", text: said }]",
        ));
    }
    for note in [
        "desk.last += Note { day: \"{today}\", text: said }",
        "desk.page = Page { name: user, notes: [Note { day: \"{today}\", text: said }] }",
    ] {
        accepted(&of(fine[0], note));
    }
    let not = [
        "facts: known.facts + [Note { day: said, text: \"\" }]",
        "facts: known.facts.map(n => Note { day: n.text, text: \"\" })",
        "page: Page { name: said, notes: [] }",
        "page: Page { name: known.facts.to_json, notes: [] }",
        "page: Page { name: user, notes: [Note { day: said, text: said }] }",
    ];
    for kept in not {
        let e = refusal(&of(kept, "desk.words = \"\""));
        assert!(
            e.contains("`remembers: known` writes untrusted text"),
            "{kept}: {e}"
        );
    }
    for note in [
        "desk.last += Note { day: said, text: said }",
        "desk.page = Page { name: \"{[Note { day: \"\", text: said }]}\", notes: [] }",
        "desk.words = \"{desk.last}\"",
        "desk.words = said",
    ] {
        let e = refusal(&of(fine[0], note));
        assert!(e.contains("is written untrusted text"), "{note}: {e}");
    }
}

fn accepted(src: &str) {
    if let Err(e) = leash::Program::parse(src) {
        panic!("{}\n{src}", e.join("\n"));
    }
}

fn refusal(src: &str) -> String {
    match leash::Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}
