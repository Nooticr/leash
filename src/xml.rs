//! What an XML document holds, asked of its text: a feed (RSS, Atom), a site
//! map, the answer of a service that speaks nothing else.
//!
//! `text.elements("item")` is each element of a name, written as it was, so
//! that the same can be asked of it again; `text.element("title")` is the
//! words of the first; `text.attribute("link", "href")` what one of its
//! attributes says.
//!
//! The text may be anybody's. Nothing it names is fetched, and no entity it
//! declares is known: the five of XML and the numbered ones are read, and any
//! other stands as it is written. What is not well formed is read as far as it
//! goes, and never stops a run.

pub mod values;

/// One piece of a document, and where it stands.
enum Bit<'t> {
    /// Characters: their text, and whether they are written as they are (a
    /// `CDATA` section), with no entity in them.
    Words(&'t str, bool),
    /// `<name …>`: its name, its attributes, and whether it is closed at once.
    Opens(&'t str, &'t str, bool),
    Closes(&'t str),
}

/// The pieces of a document in their order, each with where it begins and ends.
struct Bits<'t> {
    text: &'t str,
    at: usize,
}

/// Where a tag ends, from its `<`: a `>` within a quoted attribute is not it.
/// A second `<` is in no tag, quoted or not, so that nothing is read twice.
fn tag_end(rest: &str) -> Option<usize> {
    let mut quote = None;
    for (i, b) in rest.bytes().enumerate().skip(1) {
        match (quote, b) {
            (_, b'<') => return None,
            (Some(q), b) if b == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'>') => return Some(i),
            _ => {}
        }
    }
    None
}

/// Where a `<!DOCTYPE …>` ends, its own declarations in `[ ]` with it.
fn doctype_end(rest: &str) -> Option<usize> {
    let close = rest.find('>')?;
    match rest[..close].find('[') {
        Some(open) => {
            let inner = open + rest[open..].find(']')?;
            Some(inner + rest[inner..].find('>')?)
        }
        None => Some(close),
    }
}

impl<'t> Iterator for Bits<'t> {
    type Item = (usize, usize, Bit<'t>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let from = self.at;
            let rest = &self.text[from..];
            if rest.is_empty() {
                return None;
            }
            // Past a piece that holds nothing to read.
            let past = |begins: &str, ends: &str| {
                let body = rest.strip_prefix(begins)?;
                Some(match body.find(ends) {
                    Some(n) => (
                        begins.len(),
                        begins.len() + n,
                        begins.len() + n + ends.len(),
                    ),
                    None => (begins.len(), rest.len(), rest.len()),
                })
            };
            if let Some((a, b, end)) = past("<![CDATA[", "]]>") {
                self.at = from + end;
                return Some((from, self.at, Bit::Words(&rest[a..b], true)));
            }
            if let Some((_, _, end)) = past("<!--", "-->").or_else(|| past("<?", "?>")) {
                self.at = from + end;
                continue;
            }
            if rest.starts_with("<!") {
                self.at = from + doctype_end(rest).map_or(rest.len(), |n| n + 1);
                continue;
            }
            let named = |s: &str| {
                s.chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_' || c == ':')
            };
            let tag = rest
                .strip_prefix('<')
                .filter(|t| named(t.strip_prefix('/').unwrap_or(t)))
                .and_then(|_| tag_end(rest));
            if let Some(end) = tag {
                self.at = from + end + 1;
                let inside = &rest[1..end];
                if let Some(name) = inside.strip_prefix('/') {
                    return Some((from, self.at, Bit::Closes(name.trim())));
                }
                let (inside, at_once) = match inside.strip_suffix('/') {
                    Some(i) => (i, true),
                    None => (inside, false),
                };
                let cut = inside
                    .find(|c: char| c.is_whitespace())
                    .unwrap_or(inside.len());
                let (name, rest) = inside.split_at(cut);
                return Some((from, self.at, Bit::Opens(name, rest, at_once)));
            }
            // Characters, up to the next `<` (a `<` that opens nothing is one).
            let first = rest.chars().next().map_or(1, char::len_utf8);
            let end = rest[first..].find('<').map_or(rest.len(), |n| first + n);
            self.at = from + end;
            return Some((from, self.at, Bit::Words(&rest[..end], false)));
        }
    }
}

/// Characters with their entities read: `&amp;`, `&#8217;`, `&#x2019;`.
fn read(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let said = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end + 1))
        });
        let (c, n) = said.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[n..];
    }
    out.push_str(rest);
}

/// An element of the name: where it begins, where what it holds begins and
/// ends, where it ends itself, and its attributes.
struct Found<'t> {
    whole: (usize, usize),
    inside: (usize, usize),
    attributes: &'t str,
}

/// The elements of a name, in their order, up to so many. One that stands
/// inside another of its name is a part of that one.
fn found<'t>(text: &'t str, name: &str, most: usize) -> Vec<Found<'t>> {
    let mut out = vec![];
    let mut open: Option<(usize, usize, &str)> = None;
    let mut deep = 0usize;
    for (from, to, bit) in (Bits { text, at: 0 }) {
        match (bit, open) {
            (Bit::Opens(n, attributes, at_once), None) if n == name => {
                if at_once {
                    out.push(Found {
                        whole: (from, to),
                        inside: (to, to),
                        attributes,
                    });
                } else {
                    open = Some((from, to, attributes));
                    deep = 0;
                }
            }
            (Bit::Opens(n, _, false), Some(_)) if n == name => deep += 1,
            (Bit::Closes(n), Some(_)) if n == name && deep > 0 => deep -= 1,
            (Bit::Closes(n), Some((begins, held, attributes))) if n == name => {
                out.push(Found {
                    whole: (begins, to),
                    inside: (held, from),
                    attributes,
                });
                open = None;
            }
            _ => {}
        }
        if out.len() >= most {
            return out;
        }
    }
    // The document ends within it: what there is of it.
    if let Some((begins, held, attributes)) = open {
        out.push(Found {
            whole: (begins, text.len()),
            inside: (held, text.len()),
            attributes,
        });
    }
    out
}

/// Each element of a name, as it is written in the document.
pub fn elements(text: &str, name: &str) -> Vec<String> {
    found(text, name, usize::MAX)
        .iter()
        .map(|e| text[e.whole.0..e.whole.1].to_string())
        .collect()
}

/// The words of the first element of a name, without the spaces around them,
/// or none when there is no such element.
pub fn element(text: &str, name: &str) -> Option<String> {
    let e = found(text, name, 1).pop()?;
    let mut out = String::new();
    let inside = &text[e.inside.0..e.inside.1];
    for (_, _, bit) in (Bits {
        text: inside,
        at: 0,
    }) {
        match bit {
            Bit::Words(w, true) => out.push_str(w),
            Bit::Words(w, false) => read(w, &mut out),
            _ => {}
        }
    }
    Some(out.trim().to_string())
}

/// What an attribute of the first element of a name that has it says.
pub fn attribute(text: &str, name: &str, key: &str) -> Option<String> {
    found(text, name, usize::MAX)
        .iter()
        .find_map(|e| said(e.attributes, key))
}

fn said(mut rest: &str, key: &str) -> Option<String> {
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim();
        let after = rest[eq + 1..].trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let body = &after[1..];
        let end = body.find(quote)?;
        if name == key {
            let mut out = String::new();
            read(&body[..end], &mut out);
            return Some(out);
        }
        rest = &body[end + 1..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0"?>
<!DOCTYPE rss [ <!ENTITY big "a lot"> ]>
<rss version="2.0"><channel>
  <title>News &amp; views</title>
  <!-- <item><title>Not one</title></item> -->
  <item>
    <title><![CDATA[Three <b>nights</b> & a day]]></title>
    <link>https://example.com/1?a=1&amp;b=2</link>
    <enclosure url="https://example.com/1.mp3?x=1&amp;y=2" type='audio/mpeg'/>
    <dc:creator>Ana&#8217;s desk</dc:creator>
  </item>
  <item><title>Second &big; &#x2019;</title></item>
</channel></rss>"#;

    #[test]
    fn a_feed_is_read() {
        let items = elements(FEED, "item");
        assert_eq!(items.len(), 2, "a comment holds none: {items:?}");
        assert_eq!(element(FEED, "title").unwrap(), "News & views");
        assert_eq!(
            element(&items[0], "title").unwrap(),
            "Three <b>nights</b> & a day"
        );
        assert_eq!(
            element(&items[0], "link").unwrap(),
            "https://example.com/1?a=1&b=2"
        );
        assert_eq!(element(&items[0], "dc:creator").unwrap(), "Ana’s desk");
        assert_eq!(
            attribute(&items[0], "enclosure", "url").unwrap(),
            "https://example.com/1.mp3?x=1&y=2"
        );
        assert_eq!(
            attribute(&items[0], "enclosure", "type").unwrap(),
            "audio/mpeg"
        );
        // An entity the document declares is not known.
        assert_eq!(element(&items[1], "title").unwrap(), "Second &big; ’");
        assert_eq!(element(&items[1], "link"), None);
        assert_eq!(attribute(&items[1], "title", "lang"), None);
        assert!(elements(FEED, "entry").is_empty());
    }

    #[test]
    fn an_element_inside_another_of_its_name_is_a_part_of_it() {
        let t = "<a><a>x</a><b/></a><a/><a k='1'>y</a><ab>z</ab>";
        assert_eq!(
            elements(t, "a"),
            ["<a><a>x</a><b/></a>", "<a/>", "<a k='1'>y</a>"]
        );
        assert_eq!(element(t, "a").unwrap(), "x");
        assert_eq!(element(t, "b").unwrap(), "");
        // The first that has it: in Atom, not every `link` has a `rel`.
        assert_eq!(attribute(t, "a", "k").unwrap(), "1");
    }

    /// Whatever the text is, it is read to its end.
    #[test]
    fn what_is_not_well_formed_is_read_as_far_as_it_goes() {
        assert_eq!(element("<a>1 < 2 & 3", "a").unwrap(), "1 < 2 & 3");
        assert_eq!(elements("<a>x<b>y", "b"), ["<b>y"]);
        assert_eq!(element("</a></a><a>x</a>", "a").unwrap(), "x");
        assert_eq!(attribute("<a k=1 j='2'>", "a", "j"), None);
        for t in [
            "<",
            "</",
            "<!",
            "<!--",
            "<![CDATA[",
            "<?",
            "<a",
            "<a k=\"",
            "&",
            "<é>&#xD800;&;é",
            "<!DOCTYPE [",
            "a<é",
            "<a/",
            "é<",
        ] {
            for i in (0..=t.len()).filter(|i| t.is_char_boundary(*i)) {
                let _ = elements(&t[..i], "a");
                let _ = element(&t[i..], "a");
                let _ = attribute(&t[i..], "a", "k");
            }
        }
        // Many begun and none ended is read once, not once for each.
        let deep = "<a>".repeat(200_000);
        let t = std::time::Instant::now();
        assert_eq!(elements(&deep, "a").len(), 1);
        for s in [
            "<a '", "<a k=", "<!>", "<!--", "<![", "&", "<", "</a", "<a k=\"",
        ] {
            let many = s.repeat(200_000);
            let _ = (elements(&many, "a"), element(&many, "a"));
            let _ = attribute(&format!("<a>{many}</a>"), "a", "k");
        }
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }
}
