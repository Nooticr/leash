//! Text written as HTML: `text.escape_html`, and `text.to_html`, which reads
//! Markdown, what models write.
//!
//! The text may be anybody's. So nothing of it comes out as a tag: HTML
//! written in it is shown as it is written, a link goes to the web, to an
//! address of mail or to a place of the same site, and a picture is a link to
//! it: one shown would tell whoever holds it that the page was opened, and
//! what its address says.

/// Blocks inside blocks, and marks inside marks, read no further than this.
const DEEPEST: usize = 12;

/// Text with what HTML reads as its own written so that it is shown.
pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Markdown as HTML: headings, paragraphs, lists, quotes, tables, code,
/// rules, and in a line bold, italic, struck out, code and links.
pub fn from_markdown(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\t', "    ");
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::with_capacity(text.len() * 5 / 4);
    blocks(&lines, 0, &mut out);
    out.trim_end().to_string()
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// ``` or ~~~, and how many.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let t = line.trim_start();
    let c = t.chars().next().filter(|c| "`~".contains(*c))?;
    let n = t.chars().take_while(|x| *x == c).count();
    let rest = t[n..].trim();
    (n >= 3 && !rest.contains('`')).then_some((c, n, rest))
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start();
    let n = t.chars().take_while(|c| *c == '#').count();
    let rest = &t[n..];
    ((1..=6).contains(&n) && indent(line) < 4 && (rest.is_empty() || rest.starts_with(' ')))
        .then(|| (n, rest.trim().trim_end_matches('#').trim_end()))
}

fn rule(line: &str) -> bool {
    let t: String = line.chars().filter(|c| *c != ' ').collect();
    t.len() >= 3 && ['-', '*', '_'].iter().any(|m| t.chars().all(|c| c == *m))
}

/// The mark of an item: whether the list is numbered, from which number, and
/// where the text of the item begins.
fn item(line: &str) -> Option<(bool, u64, usize)> {
    let at = indent(line);
    let t = &line[at..];
    let (ordered, from, mark) = if t.starts_with(['-', '*', '+']) {
        (false, 1, 1)
    } else {
        let digits = t.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 || digits > 9 || !t[digits..].starts_with(['.', ')']) {
            return None;
        }
        (true, t[..digits].parse().ok()?, digits + 1)
    };
    let after = &t[mark..];
    if !after.is_empty() && !after.starts_with(' ') || rule(line) {
        return None;
    }
    let gap = indent(after).clamp(1, 4);
    Some((ordered, from, at + mark + gap))
}

fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t
        .strip_suffix('|')
        .filter(|x| !x.ends_with('\\'))
        .unwrap_or(t);
    let mut out = vec![String::new()];
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                out.iter_mut()
                    .last()
                    .unwrap_or(&mut String::new())
                    .push('|');
            }
            '|' => out.push(String::new()),
            c => out.iter_mut().last().unwrap_or(&mut String::new()).push(c),
        }
    }
    out.iter().map(|c| c.trim().to_string()).collect()
}

/// `| --- | :-: |`: the line under the heads of a table.
fn under_heads(line: &str) -> bool {
    line.contains('-')
        && line.contains('|')
        && cells(line).iter().all(|c| {
            let c = c.trim_start_matches(':').trim_end_matches(':');
            !c.is_empty() && c.chars().all(|x| x == '-')
        })
}

fn begins_a_block(line: &str) -> bool {
    heading(line).is_some()
        || fence(line).is_some()
        || rule(line)
        || line.trim_start().starts_with('>')
        || item(line).is_some()
}

fn blocks(lines: &[&str], deep: usize, out: &mut String) {
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if blank(line) {
            i += 1;
            continue;
        }
        if let Some((mark, n, lang)) = fence(line) {
            let by = indent(line);
            let end = lines[i + 1..]
                .iter()
                .position(|l| {
                    fence(l).is_some_and(|(m, k, rest)| m == mark && k >= n && rest.is_empty())
                })
                .map_or(lines.len(), |k| i + 1 + k);
            let lang = lang.split_whitespace().next().unwrap_or("");
            match lang.is_empty() {
                true => out.push_str("<pre><code>"),
                false => out.push_str(&format!("<pre><code class=\"language-{}\">", escaped(lang))),
            }
            for l in &lines[i + 1..end] {
                out.push_str(&escaped(&l[indent(l).min(by)..]));
                out.push('\n');
            }
            out.push_str("</code></pre>\n");
            i = end + 1;
        } else if let Some((n, text)) = heading(line) {
            out.push_str(&format!("<h{n}>{}</h{n}>\n", inline(text)));
            i += 1;
        } else if rule(line) {
            out.push_str("<hr>\n");
            i += 1;
        } else if line.trim_start().starts_with('>') && deep < DEEPEST {
            let mut inside = vec![];
            while i < lines.len() && !blank(lines[i]) {
                let t = lines[i].trim_start();
                match t.strip_prefix('>') {
                    Some(t) => inside.push(t.strip_prefix(' ').unwrap_or(t)),
                    // A line of the same paragraph, its mark left out.
                    None if !begins_a_block(t) => inside.push(t),
                    None => break,
                }
                i += 1;
            }
            out.push_str("<blockquote>\n");
            blocks(&inside, deep + 1, out);
            out.push_str("</blockquote>\n");
        } else if let Some((ordered, from, _)) = item(line).filter(|_| deep < DEEPEST) {
            i = list(lines, i, ordered, from, deep, out);
        } else if i + 1 < lines.len() && line.contains('|') && under_heads(lines[i + 1]) {
            i = table(lines, i, out);
        } else {
            let from = i;
            i += 1;
            while i < lines.len() && !blank(lines[i]) && !begins_a_block(lines[i]) {
                i += 1;
            }
            out.push_str("<p>");
            paragraph(&lines[from..i], out);
            out.push_str("</p>\n");
        }
    }
}

/// The lines of a paragraph. One that ends with two spaces, or with `\`, is
/// a line of its own.
fn paragraph(lines: &[&str], out: &mut String) {
    let mut text = String::new();
    for (k, l) in lines.iter().enumerate() {
        let last = k + 1 == lines.len();
        let cut = l.trim_end().strip_suffix('\\').filter(|_| !last);
        text.push_str(cut.unwrap_or(l).trim());
        if !last {
            // A mark no text holds: control characters are not shown.
            text.push_str(if cut.is_some() || l.ends_with("  ") {
                "\u{1}"
            } else {
                "\n"
            });
        }
    }
    out.push_str(&inline(&text).replace('\u{1}', "<br>\n"));
}

fn list(
    lines: &[&str],
    from: usize,
    ordered: bool,
    first: u64,
    deep: usize,
    out: &mut String,
) -> usize {
    let base = indent(lines[from]);
    match (ordered, first) {
        (false, _) => out.push_str("<ul>\n"),
        (true, 1) => out.push_str("<ol>\n"),
        (true, n) => out.push_str(&format!("<ol start=\"{n}\">\n")),
    }
    let mut i = from;
    while i < lines.len() {
        let Some((o, _, begins)) = item(lines[i]).filter(|_| indent(lines[i]) < base + 4) else {
            break;
        };
        if o != ordered || indent(lines[i]) + 1 < base {
            break;
        }
        let head = lines[i].get(begins..).unwrap_or("");
        let mut inside: Vec<&str> = vec![head];
        i += 1;
        let mut loose = false;
        while i < lines.len() {
            let l = lines[i];
            if blank(l) {
                // What comes after a blank line is the item's if it is as far
                // in as its text.
                let next = lines[i..].iter().find(|l| !blank(l));
                if next.is_some_and(|n| indent(n) >= begins.min(base + 2)) {
                    inside.push("");
                    loose = true;
                    i += 1;
                    continue;
                }
                break;
            }
            if indent(l) >= begins.min(base + 2) {
                inside.push(&l[indent(l).min(begins)..]);
            } else if begins_a_block(l) {
                break;
            } else {
                inside.push(l.trim_start());
            }
            i += 1;
        }
        out.push_str("<li>");
        // Its first lines, up to a block inside it, are its text.
        let own = match loose {
            true => 0,
            false => {
                let n = inside[1..].iter().position(|l| begins_a_block(l));
                match begins_a_block(inside[0]) {
                    true => 0,
                    false => n.map_or(inside.len(), |n| n + 1),
                }
            }
        };
        if own > 0 {
            paragraph(&inside[..own], out);
        }
        if own < inside.len() {
            out.push('\n');
            blocks(&inside[own..], deep + 1, out);
        }
        out.push_str("</li>\n");
        // A blank line between two items is still one list.
        let next = lines[i..].iter().position(|l| !blank(l)).map(|n| i + n);
        if let Some(n) = next.filter(|n| item(lines[*n]).is_some_and(|(o, ..)| o == ordered)) {
            i = n;
        }
    }
    out.push_str(if ordered { "</ol>\n" } else { "</ul>\n" });
    i.max(from + 1)
}

fn table(lines: &[&str], from: usize, out: &mut String) -> usize {
    let side: Vec<&str> = cells(lines[from + 1])
        .iter()
        .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
            (true, true) => " style=\"text-align:center\"",
            (false, true) => " style=\"text-align:right\"",
            _ => "",
        })
        .collect();
    let row = |line: &str, tag: &str, out: &mut String| {
        out.push_str("<tr>");
        let all = cells(line);
        for (k, side) in side.iter().enumerate() {
            let text = all.get(k).map_or("", String::as_str);
            out.push_str(&format!("<{tag}{side}>{}</{tag}>", inline(text)));
        }
        out.push_str("</tr>\n");
    };
    out.push_str("<table>\n<thead>\n");
    row(lines[from], "th", out);
    out.push_str("</thead>\n<tbody>\n");
    let mut i = from + 2;
    while i < lines.len() && !blank(lines[i]) && lines[i].contains('|') {
        row(lines[i], "td", out);
        i += 1;
    }
    out.push_str("</tbody>\n</table>\n");
    i
}

/// Where a link may go: the web, an address of mail, or this same site.
fn goes_to(url: &str) -> Option<String> {
    let url = url.trim();
    let low = url.to_ascii_lowercase();
    let plain = !url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\');
    let known = ["https://", "http://", "mailto:"]
        .iter()
        .any(|s| low.starts_with(s));
    let here = url.starts_with('#') || url.starts_with('/') && !url.starts_with("//");
    (plain && (known || here)).then(|| escaped(url))
}

fn link(url: &str, inside: &str, out: &mut String) -> bool {
    let Some(to) = goes_to(url) else { return false };
    out.push_str(&format!(
        "<a href=\"{to}\" rel=\"noopener noreferrer\">{inside}</a>"
    ));
    true
}

fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    marks(text, 0, &mut out);
    out
}

fn marks(text: &str, deep: usize, out: &mut String) {
    let bytes = text.as_bytes();
    // What was looked for from here on and is not there: a text of a
    // thousand `*` is read once, not a thousand times.
    let mut missing: Vec<&str> = vec![];
    let mut i = 0;
    let mut shown = 0;
    let word = |k: usize| k < bytes.len() && (bytes[k].is_ascii_alphanumeric() || bytes[k] >= 128);
    while i < bytes.len() {
        let rest = &text[i..];
        let (took, piece) = match bytes[i] {
            b'\\' if rest[1..].starts_with(|c: char| c.is_ascii_punctuation()) => {
                (2, escaped(&rest[1..2]))
            }
            b'`' => {
                let n = rest.bytes().take_while(|b| *b == b'`').count();
                let mark = &rest[..n];
                let mut at = n;
                let end = loop {
                    if missing.contains(&mark) {
                        break None;
                    }
                    let Some(k) = rest[at..].find(mark).map(|k| at + k) else {
                        missing.push(mark);
                        break None;
                    };
                    let run = rest[k..].bytes().take_while(|b| *b == b'`').count();
                    if run == n {
                        break Some(k);
                    }
                    at = k + run;
                };
                match end {
                    Some(k) => {
                        let code = rest[n..k].replace(['\n', '\u{1}'], " ");
                        let code = match code.strip_prefix(' ').and_then(|c| c.strip_suffix(' ')) {
                            Some(c) if !c.trim().is_empty() => c.to_string(),
                            _ => code,
                        };
                        (k + n, format!("<code>{}</code>", escaped(&code)))
                    }
                    None => (n, mark.to_string()),
                }
            }
            b'*' | b'_' | b'~' if deep < DEEPEST => {
                let c = bytes[i];
                let twice = rest.len() > 1 && bytes[i + 1] == c;
                let mark = &rest[..if twice { 2 } else { 1 }];
                let n = mark.len();
                // `snake_case` and `2 * 3` are what they are.
                let opens = i + n < bytes.len()
                    && !bytes[i + n].is_ascii_whitespace()
                    && (c == b'*' || i == 0 || !word(i - 1))
                    && (c != b'~' || twice);
                let mut at = n;
                let end = loop {
                    if !opens || missing.contains(&mark) {
                        break None;
                    }
                    let Some(k) = rest[at..].find(mark).map(|k| at + k) else {
                        missing.push(mark);
                        break None;
                    };
                    let run = rest[k..].bytes().take_while(|b| *b == c).count();
                    let before = rest.as_bytes()[k - 1];
                    let closes =
                        !before.is_ascii_whitespace() && k > n && (c != b'_' || !word(i + k + run));
                    // `**a *b***`: the last of a run closes the outer one.
                    if closes && (n == 2 || run != 2) {
                        break Some(if run > n { k + run - n } else { k });
                    }
                    at = k + run;
                };
                match end {
                    Some(k) => {
                        let tag = match (c, n) {
                            (b'~', _) => "del",
                            (_, 2) => "strong",
                            _ => "em",
                        };
                        let mut inside = String::new();
                        marks(&rest[n..k], deep + 1, &mut inside);
                        (k + n, format!("<{tag}>{inside}</{tag}>"))
                    }
                    None => (n, mark.to_string()),
                }
            }
            b'!' if rest.starts_with("![") => match bracketed(&rest[1..], &mut missing) {
                Some((name, url, took)) => {
                    let mut piece = String::new();
                    let name = if name.trim().is_empty() { url } else { name };
                    if !link(url, &escaped(name), &mut piece) {
                        piece = escaped(&rest[..1 + took]);
                    }
                    (1 + took, piece)
                }
                None => (1, "!".to_string()),
            },
            b'[' if deep < DEEPEST => match bracketed(rest, &mut missing) {
                Some((name, url, took)) => {
                    let (mut inside, mut piece) = (String::new(), String::new());
                    marks(name, DEEPEST - 1, &mut inside);
                    if !link(url, &inside, &mut piece) {
                        piece = escaped(&rest[..took]);
                    }
                    (took, piece)
                }
                None => (1, "[".to_string()),
            },
            // `<https://...>`, and an address as it stands.
            b'<' if rest.starts_with("<http") => match rest.find('>') {
                Some(k) if goes_to(&rest[1..k]).is_some() => {
                    let mut piece = String::new();
                    link(&rest[1..k], &escaped(&rest[1..k]), &mut piece);
                    (k + 1, piece)
                }
                _ => (1, "&lt;".to_string()),
            },
            b'h' if (rest.starts_with("https://") || rest.starts_with("http://"))
                && (i == 0 || !word(i - 1))
                && deep != DEEPEST - 1 =>
            {
                let end = rest
                    .find(|c: char| c.is_whitespace() || c.is_control() || "<>\"'`|*".contains(c))
                    .unwrap_or(rest.len());
                let mut url = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '_']);
                if url.ends_with(')') && !url.contains('(') {
                    url = url.trim_end_matches(')');
                }
                let mut piece = String::new();
                match url.len() > 8 && link(url, &escaped(url), &mut piece) {
                    true => (url.len(), piece),
                    false => (4, "http".to_string()),
                }
            }
            _ => {
                i += 1;
                while !text.is_char_boundary(i) {
                    i += 1;
                }
                continue;
            }
        };
        out.push_str(&escaped(&text[shown..i]));
        out.push_str(&piece);
        i += took;
        shown = i;
    }
    out.push_str(&escaped(&text[shown..]));
}

/// `[name](url)`, or `[name](url "title")`: its name, its address and how
/// long it is.
fn bracketed<'t>(rest: &'t str, missing: &mut Vec<&'t str>) -> Option<(&'t str, &'t str, usize)> {
    if missing.contains(&"](") {
        return None;
    }
    let Some(mid) = rest.find("](") else {
        missing.push("](");
        return None;
    };
    let name = &rest[1..mid];
    // Another begins inside: that one is the link.
    if name.contains('[') || name.contains('\u{1}') {
        return None;
    }
    let after = &rest[mid + 2..];
    let mut open = 0;
    let end = after
        .char_indices()
        .take(4_000)
        .find_map(|(k, c)| match c {
            '(' => {
                open += 1;
                None
            }
            ')' if open == 0 => Some(k),
            ')' => {
                open -= 1;
                None
            }
            _ => None,
        })?;
    let inside = after[..end].trim();
    let url = match inside.split_once(char::is_whitespace) {
        Some((u, title)) if title.trim().starts_with(['"', '\'']) => u,
        _ => inside,
    };
    let url = url
        .strip_prefix('<')
        .and_then(|u| u.strip_suffix('>'))
        .unwrap_or(url);
    Some((name, url, mid + 2 + end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_as_a_model_writes_it() {
        let html = from_markdown(
            "# Plan\n\nTwo **big** ideas, and *one* `a < b`.\nSee [the page](https://x.example/a?b=1&c=2).\n\n- first\n- second\n  - inside\n\n1. one\n2. two\n\n> said\n\n| Name | Price |\n| --- | ---: |\n| Oak | 12 |\n\n```rust\nlet a = 1 < 2;\n```\n---",
        );
        assert_eq!(
            html,
            "<h1>Plan</h1>\n<p>Two <strong>big</strong> ideas, and <em>one</em> <code>a &lt; b</code>.\nSee <a href=\"https://x.example/a?b=1&amp;c=2\" rel=\"noopener noreferrer\">the page</a>.</p>\n<ul>\n<li>first</li>\n<li>second\n<ul>\n<li>inside</li>\n</ul>\n</li>\n</ul>\n<ol>\n<li>one</li>\n<li>two</li>\n</ol>\n<blockquote>\n<p>said</p>\n</blockquote>\n<table>\n<thead>\n<tr><th>Name</th><th style=\"text-align:right\">Price</th></tr>\n</thead>\n<tbody>\n<tr><td>Oak</td><td style=\"text-align:right\">12</td></tr>\n</tbody>\n</table>\n<pre><code class=\"language-rust\">let a = 1 &lt; 2;\n</code></pre>\n<hr>"
        );
    }

    #[test]
    fn nothing_of_the_text_is_a_tag() {
        for t in [
            "<script>alert(1)</script>",
            "[x](javascript:alert(1))",
            "[x](JaVaScRiPt:alert(1))",
            "[x](//evil.example)",
            "[x](data:text/html,<script>)",
            "![x](javascript:alert(1))",
            "[a\" onclick=\"b](https://x.example/\"onmouseover=\"c)",
            "<https://x.example/\"><img src=x>",
            "```\"><script>\nx\n```",
            "| <b> |\n| --- |\n| <img> |",
            "https://x.example/\"><script>",
        ] {
            let html = from_markdown(t);
            let low = html.to_lowercase();
            assert!(!low.contains("<script"), "{t}: {html}");
            assert!(!low.contains("<img"), "{t}: {html}");
            assert!(!low.contains("<b>"), "{t}: {html}");
            assert!(!low.contains("href=\"javascript"), "{t}: {html}");
            assert!(!low.contains("href=\"data"), "{t}: {html}");
            assert!(!low.contains("href=\"//"), "{t}: {html}");
            // Every quote is one this module wrote.
            assert!(!low.contains("\" onclick"), "{t}: {html}");
            assert!(!low.contains("\"onmouse"), "{t}: {html}");
        }
        assert_eq!(
            from_markdown("![a chart](https://x.example/a.png)"),
            "<p><a href=\"https://x.example/a.png\" rel=\"noopener noreferrer\">a chart</a></p>"
        );
    }

    #[test]
    fn words_that_look_like_marks_are_words() {
        assert_eq!(
            from_markdown("a snake_case_name, 2 * 3 * 4"),
            "<p>a snake_case_name, 2 * 3 * 4</p>"
        );
        assert_eq!(from_markdown(r"\*not bold\*"), "<p>*not bold*</p>");
        assert_eq!(
            from_markdown("**a *b***"),
            "<p><strong>a <em>b</em></strong></p>"
        );
        assert_eq!(from_markdown("one  \ntwo"), "<p>one<br>\ntwo</p>");
        assert_eq!(
            from_markdown("été **ça** 你好 *好*"),
            "<p>été <strong>ça</strong> 你好 <em>好</em></p>"
        );
        assert_eq!(
            from_markdown("3) c\n4) d"),
            "<ol start=\"3\">\n<li>c</li>\n<li>d</li>\n</ol>"
        );
        assert_eq!(from_markdown(""), "");
    }

    /// A text made to take for ever: thousands of marks that close nothing.
    #[test]
    fn a_text_of_marks_ends() {
        let begun = std::time::Instant::now();
        for t in [
            "*", "**a", "_a ", "`", "``a`", "[", "[a](", "![", "> ", "- ", "| ", "~~a", "#", "\\",
            "<http", "(", "*a **b ",
        ] {
            for text in [
                t.repeat(20_000),
                format!("{}\n", t).repeat(5_000),
                format!("{t}\n\n").repeat(5_000),
            ] {
                from_markdown(&text);
            }
        }
        // What is pasted together at random never cuts a letter in two.
        let bits = [
            "*",
            "**",
            "_",
            "`",
            "é",
            "[",
            "](",
            ")",
            "\n",
            "\n\n",
            "- ",
            "1. ",
            "> ",
            "|",
            "---",
            " ",
            "a",
            "```",
            "https://é.example/",
            "\\",
            "<",
            "你",
            "~~",
            "#  ",
        ];
        let mut n: u64 = 7;
        for _ in 0..20_000 {
            let mut text = String::new();
            for _ in 0..12 {
                n = n
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                text.push_str(bits[(n >> 33) as usize % bits.len()]);
            }
            from_markdown(&text);
        }
        assert!(begun.elapsed().as_secs() < 60, "{:?}", begun.elapsed());
    }
}
