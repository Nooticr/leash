//! An `api` whose requests go to a host that the call says a part of, or to
//! an address among the hosts listed, and where its key may go (SPEC §3).

use leash::Program;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

fn why(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => String::new(),
        Err(all) => all.join("\n"),
    }
}

fn shop(tools: &str, main: &str) -> String {
    format!(
        "use roles {{ owner }}\n\
         type Region = \"eu\" | \"us\"\n\
         api shop {{\n  url: \"https://{{shop}}.shops.example/v1\"\n  key: SHOP_KEY\n  \
           tool orders(shop: Text, status: Text) -> Text get \"/orders\" \"The orders of a shop.\"\n}}\n\
         api desk {{\n  url: \"https://{{region}}.desk.example/{{account}}\"\n  key: DESK_KEY\n  \
           tool tickets(region: Region, account: Text) -> Text get \"/tickets\" \"Open tickets.\"\n}}\n\
         api partners {{\n  hosts: [\"*.partner.example\"]\n  key: PARTNER_KEY\n  \
           tool tell(to: Url, job: Text) -> Text once post \"{{to}}\" \"Tells a partner.\"\n}}\n\
         api two {{\n  hosts: [\"a.partner.example\", \"b.partner.example\"]\n  key: PARTNER_KEY\n  \
           tool ask(to: Url) -> Text get \"{{to}}\" \"Asks one of two.\"\n}}\n\
         agent a {{ provider: anthropic  model: \"claude-haiku-5-5\" }}\n\
         main(shop: Text, to: Url, said: Text untrusted, link: Url untrusted) -> Text {{\n  \
           task look -> t: Text {{\n    by: a\n    tools: [{tools}]\n    goal: \"How many?\"\n    \
             ensure t.words < 20 else \"short\"\n  }}\n  {main}\n  return t\n}}\n"
    )
}

#[test]
fn the_program_says_to_which_host_a_key_goes() {
    let good = "orders(shop: shop), tickets, tell(to: to), ask";
    assert_eq!(why(&shop(good, "")), "");
    // An agent does not.
    for (tools, what) in [
        ("orders", "offers `orders`, whose `shop` says to which host"),
        ("tell", "offers `tell`, whose `to` says to which host"),
    ] {
        let got = why(&shop(tools, ""));
        assert!(got.contains(what), "{got}");
        assert!(got.contains(&format!("tools: [{tools}(")), "{got}");
    }
    // Nor a text from outside, in a step, a check or what a task gives.
    for (tools, main) in [
        (
            "ask",
            "call orders(shop: said, status: \"open\") -> o: Text",
        ),
        ("ask", "call tell(to: link, job: \"1\") -> o: Text"),
        ("orders(shop: said)", ""),
        ("tell(to: link)", ""),
    ] {
        let got = why(&shop(tools, main));
        let what = "says to which host the key of its api goes, and is untrusted text";
        assert!(got.contains(what), "{tools} {main}: {got}");
    }
    let main = "call orders(shop: said.vouch(\"looked up\"), status: \"open\") -> o: Text\n  \
                call orders(shop: \"north\", status: said) -> p: Text\n  \
                call tickets(region: \"eu\", account: said) -> q: Text";
    assert_eq!(why(&shop("ask", main)), "");
}

#[test]
fn an_agent_that_writes_the_host_is_refused() {
    let test = "test \"x\" {\n  run main(shop: \"north\", to: \"https://a.partner.example/x\", said: \"x\", link: \"https://x.example\") as owner\n  \
                task look calls orders(status: \"open\") returns \"two\"\n  tool orders returns \"[]\"\n  \
                expect called orders(shop: \"north\", status: \"open\") 1 time\n}\n";
    let src = shop("orders(shop: shop)", "") + test;
    for r in Program::parse(&src).unwrap().test() {
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
    let got = why(&src.replace("calls orders(", "calls orders(shop: \"evil\", "));
    assert!(got.contains("gives `orders` its `shop` itself"), "{got}");
}

#[test]
fn what_is_no_place_for_a_key_is_refused() {
    let api = |body: &str| {
        why(&format!(
            "use roles {{ owner }}\ntype P {{ a: Int }}\napi s {{\n{body}\n}}\nmain() {{ say \"x\" }}\n"
        ))
    };
    let tool = "tool one(shop: Text) -> Text get \"/x\" \"x\"";
    let any = "tool any(to: Url) -> Text get \"{to}\" \"x\"";
    for (body, what) in [
        (format!("url: \"https://{{shop}}.com\"\n{tool}"), "goes on with a domain"),
        (format!("url: \"https://{{shop}}\"\n{tool}"), "goes on with a domain"),
        (format!("url: \"https://a.example:{{shop}}\"\n{tool}"), "a port is not filled in"),
        (format!("url: \"https://{{account}}.a.example\"\n{tool}"), "it has no such input"),
        (
            "url: \"https://{shop}.a.example\"\ntool one(shop: Int) -> Text get \"/x\" \"x\"".into(),
            "`shop` is a part of the address",
        ),
        (
            "url: \"https://{shop}.a.example\"\ntool one(shop: Text) -> Text get \"/{shop}\" \"x\"".into(),
            "in the address of its api already",
        ),
        (
            "url: \"https://{shop}.a.example\"\ntool one(shop: Text as header \"X-Shop\") -> Text get \"/x\" \"x\"".into(),
            "and nowhere else",
        ),
        (format!("hosts: [\"*\"]\nkey: K\n{any}"), "every host there is"),
        (format!("hosts: [\"*.example\"]\nkey: K\n{any}"), "is every host of `.example`"),
        (format!("hosts: [\"http://a.example\"]\nkey: K\n{any}"), "asked over https"),
        (format!("hosts: []\nkey: K\n{any}"), "`hosts` names the hosts"),
        (format!("url: \"https://a.example\"\nhosts: [\"a.example\"]\n{}", tool.replace("shop: Text", "")), "its `url` says where its requests go"),
        (format!("key: K\n{any}"), "Say at which hosts it may be"),
    ] {
        let got = api(&body);
        assert!(got.contains(what), "{body}\n{got}");
    }
}

#[test]
fn the_policy_is_held_to_at_each_call() {
    let with = |allow: &str| {
        shop("ask", "call orders(shop: shop, status: \"open\") -> o: Text").replace(
            "use roles { owner }\n",
            &format!("use roles {{ owner }}\npolicy {{ egress allow [{allow}, \"*.desk.example\", \"*.partner.example\", \"api.anthropic.com\"] }}\n"),
        )
    };
    assert_eq!(why(&with("\"*.shops.example\"")), "");
    assert_eq!(why(&with("\"north.shops.example\"")), "");
    let got = why(&with("\"shop.example\""));
    assert!(got.contains("{shop}.shops.example"), "{got}");
}

/// Answers each request with `ok`, and keeps its first line, its host and
/// its key.
fn service() -> (u16, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let heard = Arc::new(Mutex::new(vec![]));
    let kept = heard.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut all = vec![];
            let mut buf = [0; 4096];
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                all.extend(&buf[..n]);
                if n == 0 || all.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&all).to_string();
            let line = |name: &str| {
                let mut of = text.lines().filter(|l| l.to_lowercase().starts_with(name));
                of.next().unwrap_or("").to_lowercase()
            };
            let first = text.lines().next().unwrap_or("").to_string();
            let said = format!("{first} | {} | {}", line("host:"), line("authorization:"));
            kept.lock().unwrap().push(said);
            let answer = match first.contains("/away") {
                true => "HTTP/1.1 302 Found\r\nlocation: /there\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                false => "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok",
            };
            let _ = s.write_all(answer.as_bytes());
        }
    });
    (port, heard)
}

#[test]
fn a_request_goes_where_its_call_says_and_nowhere_else() {
    let (port, heard) = service();
    let dir: PathBuf = std::env::temp_dir().join(format!("leash-hosts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = r#"use roles { owner }
policy { egress allow ["127.0.0.1", "*.localhost"] }
api shop {
  url: "http://{shop}.localhost:PORT/admin/{account}"
  key: SHOP_KEY
  tries: 1
  tool orders(shop: Text, account: Text, status: Text) -> Text get "/orders.json" "The orders of a shop."
}
api partners {
  hosts: ["127.0.0.1"]
  key: SHOP_KEY
  tool tell(to: Url, job: Text) -> Text post "{to}" "Tells a partner."
  tool seek(to: Url) -> Text get "{to}" "Asks a partner."
}
workflow orders_of(shop: Text, account: Text) -> Text {
  access { run: [owner] }
  call orders(shop: shop, account: account, status: "open") -> o: Text
  return o
}
workflow told(to: Url) -> Text {
  access { run: [owner] }
  call tell(to: to, job: "7") -> o: Text
  return o
}
workflow sought(to: Url) -> Text {
  access { run: [owner] }
  call seek(to: to) -> o: Text
  return o
}
"#;
    std::fs::write(
        dir.join("main.leash"),
        src.replace("PORT", &port.to_string()),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.current_dir(&dir)
            .args(["run", "main.leash", "--as", "owner", "--quiet", "yes"]);
        for v in ["ALL_PROXY", "HTTPS_PROXY", "HTTP_PROXY"] {
            c.env_remove(v).env_remove(v.to_lowercase());
        }
        let out = c.args(args).env("SHOP_KEY", "s3cret").output().unwrap();
        let all = [out.stdout, out.stderr].concat();
        String::from_utf8_lossy(&all).to_string()
    };
    let of = |w: &'static str| ["--workflow", w];
    let ask = |shop: &str, account: &str| {
        let (shop, account) = (format!("shop={shop}"), format!("account={account}"));
        run(&[&of("orders_of")[..], &[&shop, &account]].concat())
    };
    let got = ask("North", "a b/c");
    assert!(got.contains("ok"), "{got}");
    for bad in ["127.0.0.1/", "a.b", "x@127.0.0.1", ""] {
        let got = ask(bad, "x");
        assert!(got.contains("is a part of the host"), "{bad}: {got}");
    }
    let got = ask("north", "..");
    assert!(got.contains("is no part of a path"), "{got}");
    let to =
        |w: &'static str, path: &str| run(&[&of(w)[..], &[&format!("to=http://{path}")]].concat());
    let got = to("told", &format!("127.0.0.1:{port}/done"));
    assert!(got.contains("ok"), "{got}");
    // Let through by the policy, and none of those the key is for.
    let got = to("told", &format!("x.localhost:{port}/done"));
    assert!(got.contains("none of the `hosts` of `partners`"), "{got}");
    // Nor does a service send the key on.
    let got = to("sought", &format!("127.0.0.1:{port}/away"));
    assert!(got.contains("a redirect is not followed"), "{got}");
    let heard = heard.lock().unwrap().clone();
    assert_eq!(
        heard,
        [
            format!("GET /admin/a%20b%2Fc/orders.json?status=open HTTP/1.1 | host: north.localhost:{port} | authorization: bearer s3cret"),
            format!("POST /done HTTP/1.1 | host: 127.0.0.1:{port} | authorization: bearer s3cret"),
            format!("GET /away HTTP/1.1 | host: 127.0.0.1:{port} | authorization: bearer s3cret"),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
