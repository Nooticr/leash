//! A person signs in to a service once, and agents act there on that person's
//! account: `account: per person` and `connect` (`src/accounts.rs`).

use leash::Program;
use serde_json::Value;

/// What every program here begins with: a calendar that is people's own.
const HEAD: &str = r#"use roles { desk, clerk }
agent helper { provider: http url: "http://a.invalid" }
type Slot { title: Text }
api calendar {
  url: "https://calendar.example.com/v1"
  oauth {
    issuer: "https://login.example.com"
    client: CALENDAR_ID
    secret: CALENDAR_SECRET
    account: per person
  }
  tool busy(day: Text) -> List<Slot> reads get "/events" "What is in the calendar that day."
  tool add(title: Text) -> Slot post "/events" once "Puts a meeting in the calendar."
  tool drop(title: Text) -> Slot post "/drop" "Takes a meeting out of the calendar."
}
"#;

fn accepted(body: &str) -> Program {
    let src = format!("{HEAD}{body}");
    Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(body: &str, why: &str) {
    let src = format!("{HEAD}{body}");
    match Program::parse(&src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

/// Plays the program's tests, and gives the calls the last one made: each
/// tool, and on whose account.
fn calls(body: &str) -> Vec<(String, String)> {
    let mut last = vec![];
    for r in accepted(body).test() {
        if std::env::var("SHOW").is_ok() {
            for e in &r.journal {
                eprintln!("{} {} {}", e["kind"], e["path"], e["data"]);
            }
        }
        assert_eq!(r.failures.join("\n"), "", "test \"{}\"", r.name);
        last = made(&r.journal);
    }
    last
}

fn made(journal: &[Value]) -> Vec<(String, String)> {
    let made = journal.iter().filter(|e| e["kind"] == "tool.called");
    let text = |v: &Value| v.as_str().unwrap_or("nobody").to_string();
    made.map(|e| (text(&e["data"]["tool"]), text(&e["data"]["account"])))
        .collect()
}

fn on(all: &[(&str, &str)]) -> Vec<(String, String)> {
    let one = |(t, w): &(&str, &str)| (format!("calendar.{t}"), w.to_string());
    all.iter().map(one).collect()
}

const PLAYED: &str = r#"
  tool busy returns []
  tool add returns Slot { title: "m" }
  tool drop returns Slot { title: "m" }
"#;

/// A call says before it whose account it is on, wherever it stands.
#[test]
fn nothing_is_called_for_nobody() {
    let why = "acts on a person's own account, and nothing before it in this block";
    refused(
        "main() -> Slot { access { run: [desk] } call add(title: \"m\") -> s: Slot return s }",
        why,
    );
    refused(
        "main() -> Int { access { run: [desk] } task t -> n: Int { by: helper goal: \"g\" tools: [busy] ensure n > 0 } return n }",
        why,
    );
    refused(
        "main() -> Int { access { run: [desk] } task t -> n: Int { by: helper goal: \"g\" ensure check busy(day: \"d\").len < n else \"no\" } return n }",
        why,
    );
    // What a block connects is its own.
    for block in [
        "if user == \"x\" { connect calendar for user timeout 1d }",
        "for u in [user] { connect calendar for u timeout 1d }",
        "parallel { connect calendar for user timeout 1d  wait 1h }",
        "parallel a { connect calendar for user timeout 1d } and b { wait 1h }",
        "race { connect calendar for user timeout 1d } or { wait 1h }",
        "try { connect calendar for user timeout 1d } on fail { skip }",
    ] {
        let body = format!("main(user: Text) -> Slot {{ access {{ run: [desk] }}\n {block}\n call add(title: \"m\") -> s: Slot return s }}");
        refused(&body, why);
    }
    // A workflow says itself whose account it acts on.
    refused(
        "workflow one() -> Slot { access { run: [desk] } call add(title: \"m\") -> s: Slot return s }\nmain(user: Text) -> Slot { access { run: [desk] } connect calendar for user timeout 1d  run one() -> s  return s }",
        why,
    );
}

#[test]
fn a_set_says_that_people_sign_in_to_it() {
    let body = |say: &str| {
        format!("api notes {{ url: \"https://n.example.com\" {say} tool list() -> Text get \"/n\" \"Lists.\" }}\nmain(user: Text) -> Text {{ access {{ run: [desk] }} connect notes for user timeout 1d  call list() -> t: Text  return t }}")
    };
    refused(&body("key: NOTES_KEY"), "nobody signs in to `notes`");
    refused(
        &body("oauth { issuer: \"https://l.example.com\" client: ID secret: S }"),
        "act on one account, the program's own",
    );
    accepted(&body(
        "oauth { issuer: \"https://l.example.com\" client: ID secret: S account: per person }",
    ));
    // One that keeps no secret, and one that is given its name by the service.
    accepted(&body(
        "oauth { token: \"https://l.example.com/t\" authorize: \"https://l.example.com/a\" client: ID account: per person }",
    ));
    accepted(&body(
        "oauth { issuer: \"https://l.example.com\" client: register account: per person }",
    ));
    // Every address said, and one that is said in place of the issuer's.
    accepted(&body(
        "oauth { token: \"https://l.example.com/t\" authorize: \"https://l.example.com/a\" renew: \"https://l.example.com/r\" register: \"https://l.example.com/n\" client: register account: per person }",
    ));
    accepted(&body(
        "oauth { issuer: \"https://l.example.com\" register: \"https://names.example.com/n\" client: register account: per person }",
    ));
    refused(
        &body("oauth { token: \"https://l.example.com/t\" client: ID account: per person }"),
        "does not say where people sign in",
    );
    refused(
        &body("oauth { token: \"https://l.example.com/t\" authorize: \"https://l.example.com/a\" client: register account: per person }"),
        "does not say where a name is asked for",
    );
    refused(
        &body("oauth { issuer: \"https://l.example.com\" register: \"https://l.example.com/n\" client: ID account: per person }"),
        "no `client: register`",
    );
    refused(
        &body("oauth { token: \"https://l.example.com/t\" renew: \"https://l.example.com/r\" client: ID secret: S }"),
        "nothing to renew with",
    );
    refused(
        &body(
            "oauth { issuer: \"https://l.example.com\" client: ID refresh: R account: per person }",
        ),
        "it acts for each person, or in one name",
    );
    refused(
        "main(user: Text) -> Int { access { run: [desk] } connect calender for user timeout 1d  return 1 }",
        "did you mean `calendar`",
    );
    refused(
        "main(user: Text) -> Int { access { run: [desk] } connect calendar for user  return 1 }",
        "says how long the run waits for them",
    );
    refused(
        "main(user: Text) -> Int { access { run: [desk] } connect calendar for [user] timeout 1d  return 1 }",
        "named by a text or a number",
    );
}

/// `issuer: discover`: a server over HTTP says who signs people in to it, and
/// what is the program's own goes nowhere by a server's word.
#[test]
fn a_server_may_say_who_signs_people_in() {
    let body = |set: &str, oauth: &str| {
        let tool = match set.starts_with("api") {
            true => "tool list() -> Text get \"/n\" \"Lists.\"",
            false => "tool list() -> Text reads \"Lists.\"",
        };
        format!("{set} {oauth} {tool} }}\nmain(user: Text) -> Text {{ access {{ run: [desk] }} connect notes for user timeout 1d  call list() -> t: Text  return t }}")
    };
    let mcp = "tools notes { url: \"https://n.example.com/mcp\"";
    let whole = "oauth { account: per person issuer: discover client: register }";
    accepted(&body(mcp, whole));
    accepted(&body(
        mcp,
        "oauth { account: per person issuer: discover client: ID scopes: [\"read\"] pkce: required }",
    ));
    accepted(&format!(
        "oauth us {{ account: per person issuer: discover client: register }}\n{}",
        body(mcp, "oauth: us")
    ));
    for (oauth, why) in [
        ("issuer: discover client: ID", "no `account: per person`"),
        (
            "account: per person issuer: discover client: ID secret: S",
            "never to one a server says",
        ),
        (
            "account: per person issuer: discover client: ID signs: K",
            "never to one a server says",
        ),
        (
            "account: per person issuer: discover client: ID authorize: \"https://l.example.com/a\"",
            "an address of its own",
        ),
        (
            "account: per person issuer: discover client: ID token: \"https://l.example.com/t\"",
            "an address of its own",
        ),
        (
            "account: per person issuer: discover client: ID resource: \"https://n.example.com\"",
            "says what its tokens are good for",
        ),
        (
            "account: per person issuer: discover client: register register: \"https://l.example.com/n\"",
            "an address of its own",
        ),
        (
            "account: per person client: register",
            "`issuer: discover` for a server that says who it is",
        ),
    ] {
        refused(&body(mcp, &format!("oauth {{ {oauth} }}")), why);
    }
    accepted(&body("api notes { url: \"https://n.example.com\"", whole));
    refused(
        &body("tools notes { command: \"notes\"", whole),
        "only the server of a `tools` block",
    );
}

/// Whoever a door lets in must not choose whose account is used.
#[test]
fn a_stranger_does_not_choose_whose_account_it_is() {
    let body = |door: &str, input: &str| {
        format!("type Who = \"ana\" | \"ben\"\nmain({input}) -> Slot {{ access {{ run: [desk] }} expose \"/book\" as desk {{ {door} }}\n connect calendar for user timeout 1d\n call add(title: \"m\") -> s: Slot return s }}")
    };
    let why = "whose account the run acts on is named by untrusted text";
    for input in ["user: Text", "user: Int", "user: Text untrusted"] {
        refused(&body("open: yes", input), why);
    }
    refused(&body("key: DOOR", "user: Text untrusted"), why);
    // Those with the program's key are the program's own.
    accepted(&body("key: DOOR", "user: Text"));
    // Who signed in is who they say, where it is read from that.
    let door = |claims: &str| format!("signed_in: \"https://l.example.com\" for \"desk\" {claims}");
    refused(&body(&door(""), "user: Text"), why);
    accepted(&body(&door("claims: { user: \"sub\" }"), "user: Text"));
}

/// Each on their own account, and after a block on that of the one around it.
#[test]
fn a_block_acts_on_its_own_account() {
    let body = format!(
        r#"main(boss: Text) -> Int {{
  access {{ run: [desk] }}
  connect calendar for boss timeout 1d
  call add(title: "first") -> a: Slot
  for u in ["ana", "ben"] {{
    call busy(day: "d") -> seen: List<Slot>
    connect calendar for u timeout 1d
    call add(title: "for {{u}}") -> b: Slot
  }}
  call add(title: "after the loop") -> c: Slot
  parallel x {{ connect calendar for "cy" timeout 1d  call add(title: "cy") -> d: Slot }}
  and y {{ wait 1h  connect calendar for "dan" timeout 1d  call add(title: "dan") -> e: Slot }}
  and z {{ wait 2h  call add(title: "side by side") -> f: Slot }}
  if boss == "boss" {{ connect calendar for "eve" timeout 1d  call add(title: "eve") -> g: Slot }}
  call add(title: "last") -> h: Slot
  connect calendar for "fay" timeout 1d
  call add(title: "fay") -> i: Slot
  return 1
}}
test "each" {{ {PLAYED} run main(boss: "boss") as desk  expect result == 1 }}"#
    );
    let want = [
        ("add", "boss"),
        ("busy", "boss"),
        ("add", "ana"),
        ("busy", "boss"),
        ("add", "ben"),
        ("add", "boss"),
        ("add", "cy"),
        ("add", "dan"),
        ("add", "boss"),
        ("add", "eve"),
        ("add", "boss"),
        ("add", "fay"),
    ];
    assert_eq!(calls(&body), on(&want));
}

/// One for whom nobody signed in: the calls after it are refused, and never
/// made on the account of whoever was connected around it.
#[test]
fn who_did_not_come_is_not_replaced() {
    let body = format!(
        r#"main() -> Text {{
  access {{ run: [desk] }}
  connect calendar for "ana" timeout 1d
  call add(title: "ana") -> a: Slot
  connect calendar for "ben" timeout 1d -> came
  if came {{ return "came" }}
  told = try {{ call add(title: "ben") -> b: Slot  yield "made" }} on fail {{ skip }}
  return work(told).failure?.reason ?? "made"
}}
test "he does not" {{
  {PLAYED}
  given calendar for "ben" not connected
  run main() as desk
  later 2d
  expect result.contains("ben is not signed in there")
}}"#
    );
    // The second was refused before anything was sent.
    assert_eq!(calls(&body), on(&[("add", "ana"), ("add", "ben")]));
}

/// What puts a call right is done on the account it was made on.
#[test]
fn an_undo_is_on_the_same_account() {
    let body = format!(
        r#"main() -> Text {{
  access {{ run: [desk] }}
  connect calendar for "cy" timeout 1d
  for u in ["ana", "ben"] {{
    connect calendar for u timeout 1d
    call add(title: u) -> s: Slot
    undo {{ call drop(title: u) }}
  }}
  fail "it was all for nothing"
}}
test "both are taken out" {{ {PLAYED} run main() as desk  expect failed "nothing" }}"#
    );
    let want = [
        ("add", "ana"),
        ("add", "ben"),
        ("drop", "ben"),
        ("drop", "ana"),
    ];
    assert_eq!(calls(&body), on(&want));
}

/// An agent calls on it, a check reads on it, and what one person's calendar
/// said is not reused for another's.
#[test]
fn an_agent_works_on_the_account_of_the_run() {
    let body = r#"main() -> Int {
  access { run: [desk] }
  for u in ["ana", "ben"] {
    connect calendar for u timeout 1d
    task count -> n: Int {
      by: helper goal: "How many?" tools: [busy] reuse: 7d
      ensure n > check busy(day: "again").len else "no"
    }
    task count_once -> m: Int { by: helper goal: "How many?" tools: [busy] reuse: 7d ensure m > 0 }
  }
  return 1
}
test "each on their own" {
  tool busy returns []
  task count calls busy(day: "d") returns 3
  task count_once calls busy(day: "d") returns 3
  run main() as desk
  expect result == 1
  expect called busy 4 times
}"#;
    let got = calls(body);
    let want = [("busy", "ana"); 3].into_iter().chain([("busy", "ben"); 3]);
    assert_eq!(got, on(&want.collect::<Vec<_>>()));
}

/// A call put off until a person allows it is made on the account it was
/// asked for on, and says so to whoever is asked.
#[test]
fn a_call_that_waits_for_a_yes_keeps_its_account() {
    let body = format!(
        r#"policy {{ approve tool_call calendar.add by clerk timeout 1d queued }}
main() -> Int {{
  access {{ run: [desk] }}
  for u in ["ana", "ben"] {{
    connect calendar for u timeout 1d
    task book -> n: Int {{ by: helper goal: "Book it." tools: [add] ensure n > 0 }}
  }}
  return 1
}}
test "both are allowed" {{
  {PLAYED}
  task book calls add(title: "m") returns 1
  run main() as desk
  answer queued add with approve
  answer queued add with approve
  expect result == 1
  expect event tool.called 2 times
}}"#
    );
    calls(&body);
}

/// Something done once is done once for each.
#[test]
fn once_is_once_for_each_person() {
    let body = r#"api mail {
  url: "https://mail.example.com"
  oauth { issuer: "https://login.example.com" client: M secret: S account: per person }
  tool send(id: Text) -> Text post "/send" once by id "Sends the letter of that number."
}
main() -> Int {
  access { run: [desk] }
  for u in ["ana", "ben", "ana"] {
    connect mail for u timeout 1d
    call send(id: "letter-1") -> s: Text
  }
  return 1
}
test "one letter for each" {
  tool send returns "sent"
  run main() as desk
  expect result == 1
  expect called send 2 times
}"#;
    let got: Vec<_> = calls(body).into_iter().map(|(_, w)| w).collect();
    assert_eq!(got[..2], ["ana", "ben"]);
}

/// The server's own addresses are taken only in a program where people sign
/// in: one that had a door there before goes on having it.
#[test]
fn the_servers_own_addresses_are_kept_free() {
    let door = |path: &str| {
        format!("one() -> Int {{ access {{ run: [desk] }} expose \"{path}\" as desk {{ key: K }} return 1 }}")
    };
    for path in ["/accounts", "/connect/x", "/connected"] {
        refused(
            &format!("workflow {}", door(path)),
            "is the server's own in a program where people sign in",
        );
        // A route, too, which any method may be asked of.
        refused(
            &format!("workflow two() -> Int {{ access {{ run: [desk] }} route get \"{path}\" as desk {{ key: K }} return 1 }}"),
            "is the server's own in a program where people sign in",
        );
        let alone = format!("use roles {{ desk }}\nworkflow {}", door(path));
        Program::parse(&alone).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    }
    accepted(&format!("workflow {}", door("/accounting")));
}

/// `redirect: "/oauth/callback"`: a path of the server, which no door has.
#[test]
fn a_person_comes_back_where_the_program_says() {
    let mail = |redirect: &str| {
        format!("api mail {{\n  url: \"https://mail.example.com\"\n  oauth {{ issuer: \"https://login.example.com\"  client: MAIL_ID  account: per person  redirect: {redirect} }}\n  tool all() -> List<Slot> reads get \"/all\" \"What came.\"\n}}\n")
    };
    for path in [
        "/connected",
        "/oauth/callback",
        "/Auth/v2.0/signin-oidc",
        "/cb",
    ] {
        accepted(&mail(&format!("\"{path}\"")));
    }
    for (path, why) in [
        (
            "\"https://agents.example.com/oauth/callback\"",
            "write the path alone, `redirect: \"/oauth/callback\"`",
        ),
        (
            "\"https://agents.example.com\"",
            "write the path alone, `redirect: \"/oauth/callback\"`",
        ),
        ("\"oauth/callback\"", "it is a path at the server's address"),
        ("\"/\"", "it is a path at the server's address"),
        ("\"/oauth/\"", "each part of a path is made of letters"),
        ("\"/oauth/{id}\"", "each part of a path is made of letters"),
        (
            "\"/oauth/../runs\"",
            "each part of a path is made of letters",
        ),
        ("\"/runs/back\"", "`/runs` is the server's own"),
        ("\"/Accounts/back\"", "`/accounts` is the server's own"),
        ("\"/desk/runs\"", "a path does not end with `runs`"),
        ("MAIL_BACK", "written in the program"),
    ] {
        refused(&mail(path), why);
    }
    let alone = "api mail {\n  url: \"https://mail.example.com\"\n  oauth { issuer: \"https://login.example.com\"  client: MAIL_ID  secret: MAIL_SECRET  redirect: \"/back\" }\n  tool all() -> List<Slot> reads get \"/all\" \"What came.\"\n}\n";
    refused(alone, "only a person comes back from a sign-in");
    // A door is somewhere else, whatever a part of it may be.
    let door = |how: &str| {
        format!("{}workflow one(id: Text = \"\") -> Int {{ access {{ run: [desk] }} {how} as desk {{ key: K }} return 1 }}", mail("\"/oauth/back\""))
    };
    for how in [
        "expose \"/oauth/back\"",
        "route get \"/oauth/back\"",
        "route get \"/oauth/{id}\"",
    ] {
        refused(
            &door(how),
            "people come back there from signing in to `mail` (its `redirect`)",
        );
    }
    accepted(&door("route get \"/oauth/{id}/more\""));
}

/// Two services of one company are signed in to with one `oauth google`: a
/// person signs in once, and both are theirs.
#[test]
fn one_sign_in_is_one_account() {
    let google = r#"use roles { desk }
oauth google {
  issuer: "https://login.example.com"
  client: GOOGLE_ID
  secret: GOOGLE_SECRET
  account: per person
}
api calendar {
  url: "https://calendar.example.com"
  oauth: google
  tool add(title: Text) -> Text post "/events" once "Puts a meeting in the calendar."
}
api mail {
  url: "https://mail.example.com"
  oauth: google
  tool send(to: Text) -> Text post "/send" once "Sends the invitation."
}
"#;
    let play = |body: &str| {
        let src = format!("{google}{body}");
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
        let mut last = vec![];
        for r in p.test() {
            assert_eq!(r.failures.join("\n"), "", "test \"{}\"", r.name);
            last = made(&r.journal);
        }
        last
    };
    for name in ["google", "calendar", "mail"] {
        let all = play(&format!(
            r#"
workflow main(who: Text) -> Text {{
  connect {name} for who "To invite them." timeout 2d -> there
  if !there {{ return "never" }}
  call add(title: "m")
  call send(to: "ana")
  return "done"
}}
test "both" {{
  given {name} for "u-7" not connected
  tool add returns "1"
  tool send returns "2"
  run main(who: "u-7") as desk
  expect result == "done"
  connect google for "u-7"
}}
test "neither" {{
  given calendar not connected
  tool add returns "1"
  tool send returns "2"
  run main(who: "u-7") as desk
  expect !called add
  expect !called send
}}
test "all are, where a test says nothing" {{
  tool add returns "1"
  tool send returns "2"
  run main(who: "u-7") as desk
  expect result == "done"
}}
"#
        ));
        let both = [("calendar.add", "u-7"), ("mail.send", "u-7")];
        let both: Vec<_> = both.map(|(t, w)| (t.to_string(), w.to_string())).into();
        assert_eq!(all, both, "{name}");
    }

    // The token of an MCP server is good at that server alone.
    let two = |step: &str, more: &str| {
        let src = format!(
            "use roles {{ desk }}\noauth desk_sign {{ issuer: \"https://login.example.com\" client: ID secret: SECRET account: per person {more} }}\ntools notes {{\n  url: \"https://notes.example.com/mcp\"\n  oauth: desk_sign\n  tool note(t: Text) -> Text \"Notes it.\"\n}}\ntools files {{\n  url: \"https://files.example.com/mcp\"\n  oauth: desk_sign\n  tool file(t: Text) -> Text \"Files it.\"\n}}\nworkflow main(who: Text) -> Text {{\n  connect {step} for who timeout 2d\n  call note(t: \"a\")\n  call file(t: \"a\")\n  return \"x\"\n}}\n"
        );
        Program::parse(&src).err().unwrap_or_default().join("\n")
    };
    assert!(
        two("notes", "").contains("`files` acts on a person's own account, and nothing before it")
    );
    let said = two("desk_sign", "");
    assert!(
        said.contains("say which tools, of `notes`, `files`"),
        "{said}"
    );
    // Unless the sign-in says what its token is for.
    let whole = "resource: \"https://example.com/\"";
    assert_eq!(two("notes", whole), "");
    assert_eq!(two("desk_sign", whole), "");
}
