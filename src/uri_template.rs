//! What an address leaves open, and how it is filled in: the forms of
//! RFC 6570 (URI Template), `/orders/{id}{?state,tags*}`.
//!
//! Two of its rules are held more strictly here. A value never brings a sign
//! that the address did not have: `{+path}` keeps the `/` of what it is given
//! and nothing else (the standard lets `?` and `#` through as well). And a
//! value that would climb out of the path, `..`, is refused.

use serde_json::Value;

/// How an expression begins: `{?`, `{/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// `{x}`: the value.
    Plain,
    /// `{+x}`: the value, whose slashes stay.
    Whole,
    /// `{#x}`: the part after a `#`.
    Fragment,
    /// `{.x}`: `.value`.
    Label,
    /// `{/x}`: `/value`.
    Segment,
    /// `{;x}`: `;x=value`.
    Matrix,
    /// `{?x}`: `?x=value`.
    Query,
    /// `{&x}`: `&x=value`.
    More,
}

impl Op {
    fn of(c: char) -> Option<Op> {
        Some(match c {
            '+' => Op::Whole,
            '#' => Op::Fragment,
            '.' => Op::Label,
            '/' => Op::Segment,
            ';' => Op::Matrix,
            '?' => Op::Query,
            '&' => Op::More,
            _ => return None,
        })
    }

    /// What stands before the first value, and between two.
    fn joins(self) -> (&'static str, &'static str) {
        match self {
            Op::Plain | Op::Whole => ("", ","),
            Op::Fragment => ("#", ","),
            Op::Label => (".", "."),
            Op::Segment => ("/", "/"),
            Op::Matrix => (";", ";"),
            Op::Query => ("?", "&"),
            Op::More => ("&", "&"),
        }
    }

    /// Whether each value has its name before it.
    fn names(self) -> bool {
        matches!(self, Op::Matrix | Op::Query | Op::More)
    }

    /// Whether a value that is none is left out, with what stands before it.
    pub fn leaves_out(self) -> bool {
        !matches!(self, Op::Plain | Op::Whole)
    }
}

/// One of the names in an expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hole<'a> {
    pub op: Op,
    pub name: &'a str,
    /// `{x*}`: each item of a list, or each entry of a map, by itself.
    pub each: bool,
    /// `{x:3}`: its first letters alone.
    pub first: Option<usize>,
}

impl Hole<'_> {
    /// `{x}`, or `{+x}`, and nothing more.
    pub fn is_plain(&self) -> bool {
        matches!(self.op, Op::Plain | Op::Whole) && !self.each && self.first.is_none()
    }

    /// Whether it goes in the query, with its name.
    pub fn in_query(&self) -> bool {
        matches!(self.op, Op::Query | Op::More)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Holes(Vec<Hole<'a>>),
}

/// An address in its pieces, or why it is none.
pub fn read(address: &str) -> Result<Vec<Piece<'_>>, String> {
    let mut all = vec![];
    let mut rest = address;
    while let Some(i) = rest.find(['{', '}']) {
        if rest[i..].starts_with('}') {
            return Err("a `}` that closes no `{`".into());
        }
        let j = i + rest[i..].find('}').ok_or("unclosed `{`")?;
        if i > 0 {
            all.push(Piece::Text(&rest[..i]));
        }
        all.push(Piece::Holes(holes(&rest[i + 1..j])?));
        rest = &rest[j + 1..];
    }
    if !rest.is_empty() {
        all.push(Piece::Text(rest));
    }
    Ok(all)
}

fn holes(said: &str) -> Result<Vec<Hole<'_>>, String> {
    let first = said.chars().next().unwrap_or(' ');
    let (op, names) = match Op::of(first) {
        Some(op) => (op, &said[1..]),
        None if "=,!@|".contains(first) => {
            return Err(format!(
                "`{{{said}}}`: `{first}` is kept for later by the standard (RFC 6570), and means nothing yet"
            ))
        }
        None => (Op::Plain, said),
    };
    let one = |one: &'_ str| -> Result<(usize, bool, Option<usize>), String> {
        if let Some(name) = one.strip_suffix('*') {
            return Ok((name.len(), true, None));
        }
        let Some((name, n)) = one.split_once(':') else {
            return Ok((one.len(), false, None));
        };
        match n.parse() {
            Ok(k) if (1..10_000).contains(&k) && !n.starts_with(['0', '+']) => {
                Ok((name.len(), false, Some(k)))
            }
            _ => Err(format!(
                "`{{{said}}}`: after the `:` stands how many letters of `{name}` go in, 1 to 9999"
            )),
        }
    };
    names
        .split(',')
        .map(|n| {
            let (end, each, first) = one(n)?;
            let name = &n[..end];
            let good = |c: char| c.is_ascii_alphanumeric() || c == '_';
            match !name.is_empty() && name.chars().all(good) {
                true => Ok(Hole {
                    op,
                    name,
                    each,
                    first,
                }),
                false => Err(format!("`{{{said}}}`: `{name}` is no name of an input")),
            }
        })
        .collect()
}

/// The name of an address that is one plain hole and no more: `{to}`.
pub fn alone(address: &str, op: Op) -> Option<&str> {
    match read(address).ok()?.as_slice() {
        [Piece::Holes(all)] => match all.as_slice() {
            [h] if h.op == op && !h.each && h.first.is_none() => Some(h.name),
            _ => None,
        },
        _ => None,
    }
}

/// Why an address in its pieces cannot be one: where its query begins.
pub fn misplaced(pieces: &[Piece]) -> Option<String> {
    let mut begun = false;
    // The one before, of a query that may be left out.
    let mut open: Option<&Hole> = None;
    for p in pieces {
        let before = open.take();
        match p {
            Piece::Text(t) => {
                begun |= t.contains('?');
                if let Some(h) = before.filter(|_| !t.starts_with(['&', '#'])) {
                    return Some(format!(
                        "`{{{}{}}}` ends the path, and \"{t}\" comes after it: a query goes on with `&`",
                        h.op.joins().0, h.name
                    ));
                }
            }
            Piece::Holes(all) => {
                let Some(h) = all.first() else { continue };
                open = Some(h).filter(|h| matches!(h.op, Op::Query | Op::More));
                let named = &h.name;
                match h.op {
                    Op::Query if begun => {
                        return Some(format!(
                        "`{{?{named}}}` begins the query, which has begun before it: `{{&{named}}}`"
                    ))
                    }
                    Op::More if !begun => {
                        return Some(format!(
                        "`{{&{named}}}` goes on with a query, and none has begun: `{{?{named}}}`"
                    ))
                    }
                    Op::Query => begun = true,
                    Op::Segment | Op::Matrix | Op::Label if begun => {
                        return Some(format!(
                            "`{{{}{named}}}` is a part of the path, and stands after the `?`",
                            h.op.joins().0
                        ))
                    }
                    _ => {}
                }
            }
        }
    }
    None
}

/// Why a value cannot be filled in.
#[derive(Debug, PartialEq)]
pub enum No<'a> {
    /// It is none, where something must stand.
    None(&'a str),
    /// It would climb out of the path.
    Climbs(&'a str, String),
}

/// An address with its values in it. `value`: what an input holds, null where
/// it is none. `called`: what a query calls it.
pub fn fill<'a>(
    pieces: &[Piece<'a>],
    value: impl Fn(&str) -> Value,
    called: impl Fn(&str) -> String,
) -> Result<String, No<'a>> {
    let mut out = String::new();
    for p in pieces {
        let holes = match p {
            Piece::Text(t) => {
                out.push_str(t);
                continue;
            }
            Piece::Holes(h) => h,
        };
        let mut before = None;
        for h in holes {
            let v = value(h.name);
            // `none` is no word of an address: nothing after the `?`, and
            // nowhere to ask before it.
            let in_query = out.contains('?') || matches!(h.op, Op::Query | Op::More);
            if nothing(&v) {
                match h.op.leaves_out() || in_query {
                    true => continue,
                    false => return Err(No::None(h.name)),
                }
            }
            let said = expanded(h, &v, &called(h.name), !in_query)?;
            let (first, next) = h.op.joins();
            // `{?a}{&b}` with no `a` begins with `b`.
            let begins = h.op == Op::More && !out.contains('?') && asks(pieces);
            let first = if begins { "?" } else { first };
            out.push_str(before.map_or(first, |()| next));
            before = Some(());
            out.push_str(&said);
        }
    }
    // Pieces that are each no way out may make one together (`{.x}` of `.`).
    let path = out.split(['?', '#']).next().unwrap_or("");
    let filled = pieces.iter().find_map(|p| match p {
        Piece::Holes(h) => h.first().map(|h| h.name),
        Piece::Text(_) => None,
    });
    let climbs = path.split('/').find(|s| crate::net::climbs(s));
    match (climbs, filled) {
        (Some(s), Some(name)) if !written(pieces, s) => Err(No::Climbs(name, s.to_string())),
        _ => Ok(out),
    }
}

fn asks(pieces: &[Piece]) -> bool {
    let of = |p: &Piece| matches!(p, Piece::Holes(h) if h.iter().any(|h| h.op == Op::Query));
    pieces.iter().any(of)
}

/// Whether the program itself wrote such a segment, whole.
fn written(pieces: &[Piece], segment: &str) -> bool {
    let texts = pieces.iter().map(|p| match p {
        Piece::Text(t) => *t,
        Piece::Holes(_) => "\0",
    });
    texts.collect::<String>().split('/').any(|s| s == segment)
}

/// What the standard calls undefined: none, and a list or a map with nothing
/// in it.
fn nothing(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(a) => a.iter().all(Value::is_null),
        Value::Object(o) => o.values().all(Value::is_null) && !is_one(v),
        _ => false,
    }
}

/// Whether it is one value, though it is kept as a record: an amount.
fn is_one(v: &Value) -> bool {
    crate::money::Money::read(v).is_ok()
}

fn expanded<'a>(h: &Hole<'a>, v: &Value, called: &str, in_path: bool) -> Result<String, No<'a>> {
    // `alone`: it may be all there is between two slashes. Of several with a
    // `,` between them none is.
    let safe = |text: &str, alone: bool| -> Result<String, No<'a>> {
        let parts: Vec<&str> = match h.op {
            Op::Whole | Op::Fragment => text.split(['/', '\\']).collect(),
            _ => vec![text],
        };
        // `..` is a way out of the path the program wrote: the server
        // (or a proxy before it) folds it into the path, and the call
        // lands on a route the program never named.
        if in_path && alone && parts.iter().any(|p| crate::net::climbs(p)) {
            return Err(No::Climbs(h.name, text.to_string()));
        }
        let parts: Vec<String> = parts.iter().map(|p| crate::live::encoded(p)).collect();
        Ok(parts.join("/"))
    };
    let named = |name: &str, said: String| match (h.op, said.is_empty()) {
        (Op::Matrix, true) => name.to_string(),
        _ => format!("{name}={said}"),
    };
    let text = |v: &Value| crate::expr::text(v);
    let (_, next) = h.op.joins();
    let whole = match v {
        Value::Array(all) => {
            let all: Vec<&Value> = all.iter().filter(|v| !v.is_null()).collect();
            let alone = all.len() == 1 || (h.each && h.op != Op::Plain && h.op != Op::Whole);
            let all = all.into_iter().map(|v| safe(&text(v), alone));
            let all = all.collect::<Result<Vec<_>, _>>()?;
            if h.each {
                let one = |said: String| match h.op.names() {
                    true => named(called, said),
                    false => said,
                };
                return Ok(all.into_iter().map(one).collect::<Vec<_>>().join(next));
            }
            all.join(",")
        }
        Value::Object(all) if !is_one(v) => {
            let mut out = vec![];
            for (k, v) in all.iter().filter(|(_, v)| !v.is_null()) {
                let (k, v) = (safe(k, false)?, safe(&text(v), false)?);
                match h.each {
                    true => out.push(match v.is_empty() && h.op == Op::Matrix {
                        true => k,
                        false => format!("{k}={v}"),
                    }),
                    false => out.extend([k, v]),
                }
            }
            if h.each {
                return Ok(out.join(next));
            }
            out.join(",")
        }
        v => {
            let said = text(v);
            match h.first {
                Some(n) => safe(&said.chars().take(n).collect::<String>(), true)?,
                None => safe(&said, true)?,
            }
        }
    };
    Ok(match h.op.names() {
        true => named(called, whole),
        false => whole,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The values that the examples of RFC 6570 are worked out with (§3.2).
    fn values(name: &str) -> Value {
        match name {
            "count" => json!(["one", "two", "three"]),
            "dom" => json!(["example", "com"]),
            "dub" => json!("me/too"),
            "hello" => json!("Hello World!"),
            "half" => json!("50%"),
            "var" => json!("value"),
            "who" => json!("fred"),
            "base" => json!("http://example.com/home/"),
            "path" => json!("/foo/bar"),
            "list" => json!(["red", "green", "blue"]),
            "keys" => json!({"semi": ";", "dot": ".", "comma": ","}),
            "v" => json!("6"),
            "x" => json!("1024"),
            "y" => json!("768"),
            "empty" => json!(""),
            "empty_keys" => json!({}),
            _ => Value::Null,
        }
    }

    fn filled(address: &str) -> Result<String, String> {
        let pieces = read(address)?;
        fill(&pieces, values, |n| n.to_string()).map_err(|e| format!("{e:?}"))
    }

    #[test]
    fn the_examples_of_the_standard() {
        for (address, is) in [
            // §1.2 and §3.2.1
            ("{count}", "one,two,three"),
            ("{count*}", "one,two,three"),
            ("{/count}", "/one,two,three"),
            ("{/count*}", "/one/two/three"),
            ("{;count}", ";count=one,two,three"),
            ("{;count*}", ";count=one;count=two;count=three"),
            ("{?count}", "?count=one,two,three"),
            ("{?count*}", "?count=one&count=two&count=three"),
            ("{&count*}", "&count=one&count=two&count=three"),
            // §3.2.2
            ("{var}", "value"),
            ("{hello}", "Hello%20World%21"),
            ("{half}", "50%25"),
            ("O{empty}X", "OX"),
            ("{x,y}", "1024,768"),
            ("{x,hello,y}", "1024,Hello%20World%21,768"),
            ("?{x,empty}", "?1024,"),
            ("?{x,undef}", "?1024"),
            ("?{undef,y}", "?768"),
            ("{var:3}", "val"),
            ("{var:30}", "value"),
            ("{list}", "red,green,blue"),
            ("{list*}", "red,green,blue"),
            ("{keys}", "semi,%3B,dot,.,comma,%2C"),
            ("{keys*}", "semi=%3B,dot=.,comma=%2C"),
            // §3.2.3, as far as `/` alone is kept
            ("{+var}", "value"),
            ("{+half}", "50%25"),
            ("O{+empty}X", "OX"),
            ("{+path}/here", "/foo/bar/here"),
            ("here?ref={+path}", "here?ref=/foo/bar"),
            ("up{+path}{var}/here", "up/foo/barvalue/here"),
            ("{+x,hello,y}", "1024,Hello%20World%21,768"),
            ("{+path,x}/here", "/foo/bar,1024/here"),
            ("{+path:6}/here", "/foo/b/here"),
            ("{+list}", "red,green,blue"),
            // §3.2.4
            ("{#var}", "#value"),
            ("foo{#empty}", "foo#"),
            ("foo{#undef}", "foo"),
            ("{#path,x}/here", "#/foo/bar,1024/here"),
            ("{#path:6}/here", "#/foo/b/here"),
            ("{#list*}", "#red,green,blue"),
            // §3.2.5
            ("{.who}", ".fred"),
            ("{.who,who}", ".fred.fred"),
            ("{.half,who}", ".50%25.fred"),
            ("www{.dom*}", "www.example.com"),
            ("X{.var}", "X.value"),
            ("X{.empty}", "X."),
            ("X{.undef}", "X"),
            ("X{.var:3}", "X.val"),
            ("X{.list}", "X.red,green,blue"),
            ("X{.list*}", "X.red.green.blue"),
            ("X{.keys}", "X.semi,%3B,dot,.,comma,%2C"),
            ("X{.keys*}", "X.semi=%3B.dot=..comma=%2C"),
            ("X{.empty_keys}", "X"),
            ("X{.empty_keys*}", "X"),
            // §3.2.6
            ("{/who}", "/fred"),
            ("{/who,who}", "/fred/fred"),
            ("{/half,who}", "/50%25/fred"),
            ("{/who,dub}", "/fred/me%2Ftoo"),
            ("{/var}", "/value"),
            ("{/var,empty}", "/value/"),
            ("{/var,undef}", "/value"),
            ("{/var,x}/here", "/value/1024/here"),
            ("{/var:1,var}", "/v/value"),
            ("{/list}", "/red,green,blue"),
            ("{/list*}", "/red/green/blue"),
            ("{/keys}", "/semi,%3B,dot,.,comma,%2C"),
            ("{/keys*}", "/semi=%3B/dot=./comma=%2C"),
            // §3.2.7
            ("{;who}", ";who=fred"),
            ("{;half}", ";half=50%25"),
            ("{;empty}", ";empty"),
            ("{;v,empty,who}", ";v=6;empty;who=fred"),
            ("{;v,undef,who}", ";v=6;who=fred"),
            ("{;x,y}", ";x=1024;y=768"),
            ("{;x,y,empty}", ";x=1024;y=768;empty"),
            ("{;x,y,undef}", ";x=1024;y=768"),
            ("{;hello:5}", ";hello=Hello"),
            ("{;list}", ";list=red,green,blue"),
            ("{;list*}", ";list=red;list=green;list=blue"),
            ("{;keys}", ";keys=semi,%3B,dot,.,comma,%2C"),
            ("{;keys*}", ";semi=%3B;dot=.;comma=%2C"),
            // §3.2.8
            ("{?who}", "?who=fred"),
            ("{?half}", "?half=50%25"),
            ("{?x,y}", "?x=1024&y=768"),
            ("{?x,y,empty}", "?x=1024&y=768&empty="),
            ("{?x,y,undef}", "?x=1024&y=768"),
            ("{?var:3}", "?var=val"),
            ("{?list}", "?list=red,green,blue"),
            ("{?list*}", "?list=red&list=green&list=blue"),
            ("{?keys}", "?keys=semi,%3B,dot,.,comma,%2C"),
            ("{?keys*}", "?semi=%3B&dot=.&comma=%2C"),
            // §3.2.9
            ("{&who}", "&who=fred"),
            ("{&half}", "&half=50%25"),
            ("?fixed=yes{&x}", "?fixed=yes&x=1024"),
            ("{&x,y,empty}", "&x=1024&y=768&empty="),
            ("{&x,y,undef}", "&x=1024&y=768"),
            ("{&var:3}", "&var=val"),
            ("{&list}", "&list=red,green,blue"),
            ("{&list*}", "&list=red&list=green&list=blue"),
            ("{&keys*}", "&semi=%3B&dot=.&comma=%2C"),
        ] {
            assert_eq!(filled(address).as_deref(), Ok(is), "{address}");
        }
    }

    #[test]
    fn what_would_climb_is_refused() {
        let with = |address: &str, v: Value| {
            let pieces = read(address).unwrap();
            fill(&pieces, |_| v.clone(), |n| n.to_string()).map_err(|e| format!("{e:?}"))
        };
        for (address, v) in [
            ("/a/{x}", json!("..")),
            ("/a/{+x}", json!("b/../../c")),
            ("/a/{x}", json!([".."])),
            ("/a/{+x}", json!(["b/", "/../c"])),
            ("/a/{+x}", json!("b\\..\\c")),
            ("/a{/x*}", json!(["b", ".."])),
            ("/a{/x}", json!("%2e%2E")),
            ("/a/{x:2}", json!("..b")),
            ("/a/{.x}", json!("")),
            ("/a/{.x}/b", json!(".")),
            ("/a/.{x}", json!("")),
        ] {
            let got = with(address, v.clone());
            assert!(got.is_err(), "{address} {v} {got:?}");
        }
        // In a query it is a word as any other.
        assert_eq!(with("/a{?x}", json!("..")).as_deref(), Ok("/a?x=.."));
        assert_eq!(with("/a{/x}", json!("b/..")).as_deref(), Ok("/a/b%2F.."));
        assert_eq!(
            with("/a{?x}", json!("b&c=d#e")).as_deref(),
            Ok("/a?x=b%26c%3Dd%23e")
        );
        assert_eq!(
            with("/a/{+x}", json!("b?c#d")).as_deref(),
            Ok("/a/b%3Fc%23d")
        );
    }

    #[test]
    fn what_is_no_address_is_said() {
        for (address, why) in [
            ("/a/{x", "unclosed `{`"),
            ("/a/x}", "a `}` that closes no `{`"),
            ("/a/{}", "is no name"),
            ("/a/{=x}", "kept for later"),
            ("/a/{x:0}", "how many letters"),
            ("/a/{x:12345}", "how many letters"),
            ("/a/{?x,}", "is no name"),
            ("/a/{x y}", "`x y` is no name"),
        ] {
            let got = read(address).unwrap_err();
            assert!(got.contains(why), "{address}: {got}");
        }
        assert_eq!(alone("{to}", Op::Plain), Some("to"));
        assert_eq!(alone("{+uri}", Op::Whole), Some("uri"));
        assert_eq!(alone("{+uri,b}", Op::Whole), None);
        assert_eq!(alone("{to:3}", Op::Plain), None);
        assert_eq!(alone("{to}/a", Op::Plain), None);
        for (address, why) in [
            ("/a?x=1{?y}", "which has begun before it: `{&y}`"),
            ("/a{?x}{?y}", "which has begun before it"),
            ("/a{&y}", "none has begun: `{?y}`"),
            ("/a{?y}{/z}", "`{/z}` is a part of the path"),
        ] {
            let got = misplaced(&read(address).unwrap()).unwrap();
            assert!(got.contains(why), "{address}: {got}");
        }
        assert_eq!(misplaced(&read("/a{/x}{?y}{&z}").unwrap()), None);
        // A query begins with what is there.
        let pieces = read("/a{?undef}{&who}").unwrap();
        let got = fill(&pieces, values, |n| n.to_string());
        assert_eq!(got.as_deref(), Ok("/a?who=fred"));
    }
}
