//! The tables of an HTML page, as an agent reads them: a row a line, its
//! cells between `|`, as in Markdown. Drawn with lines, a table is as wide as
//! its widest cell and cuts a link's address over several of its lines.
//!
//! A table that only lays a page out (another table in it, a heading, one
//! column) is no table to a reader: its cells are read one after the other.

use html2text::config::Config;
use html2text::render::TextDecorator;
use html2text::{Element, Handle, RcDom};
use std::collections::HashMap;
use std::rc::Rc;

/// Around the number of a table where its text goes, and between two cells.
const HERE: char = '\u{E000}';
const NEXT: char = '\u{E001}';
/// A cell longer than this is a part of a page, not of a table.
const MOST_CELL: usize = 2000;
/// The most columns or rows one cell is taken to span.
const MOST_SPAN: usize = 100;

/// The page as text, `width` characters a line at most outside its tables.
pub fn text<D: TextDecorator>(
    html: &[u8],
    width: usize,
    with: impl Fn() -> Config<D>,
) -> Option<String> {
    let dom = with().parse_html(html).ok()?;
    let found = tables(&dom);
    let mut cells: Vec<Handle> = vec![];
    let mut drawn = vec![];
    // (A table within another is put in its place before the other is.)
    for t in found.iter().rev() {
        if t.lays_out {
            let of_rows = t
                .rows
                .iter()
                .flat_map(|r| r.cells.iter().map(|c| c.0.clone()));
            let all: Vec<Handle> = t.caption.iter().cloned().chain(of_rows).collect();
            let parts = made(&with, &"<div></div>".repeat(all.len()))?;
            for (cell, part) in all.iter().zip(&parts) {
                moved(cell, part);
            }
            put(t, parts);
            continue;
        }
        cells.extend(t.caption.iter().cloned());
        cells.extend(
            t.rows
                .iter()
                .flat_map(|r| r.cells.iter().map(|c| c.0.clone())),
        );
        let mark = format!("<p>{HERE}{}{HERE}</p>", drawn.len());
        put(t, made(&with, &mark)?);
        drawn.push(t);
    }
    // Every cell of the page in one go, each apart from the next.
    let mut said = match cells.is_empty() {
        true => vec![],
        false => {
            let all = with().parse_html(&b"<div></div>"[..]).ok()?;
            let parts = made(
                &with,
                &format!("<div></div><p>{NEXT}</p>").repeat(cells.len()),
            )?;
            for (i, cell) in cells.iter().enumerate() {
                moved(cell, parts.get(i * 2)?);
            }
            *body(&all)?.children.borrow_mut() = parts;
            let text = rendered(&with, &all, MOST_CELL + 1000)?;
            split(&text)
        }
    }
    .into_iter();
    let mut texts: Vec<Option<String>> = vec![];
    for t in &drawn {
        texts.push(Some(t.written(&mut said)));
    }
    let text = rendered(&with, &dom, width)?;
    let mut out = String::with_capacity(text.len());
    let mut left = text.as_str();
    while let Some((before, after)) = left.split_once(HERE) {
        out.push_str(before);
        left = after;
        // (Each is written once, whatever marks a page holds of its own.)
        if let Some((n, after)) = after.split_once(HERE) {
            if let Some(t) = n
                .parse::<usize>()
                .ok()
                .and_then(|n| texts.get_mut(n)?.take())
            {
                // In a quotation or a list, each line begins as the first.
                let line = out.rsplit('\n').next().unwrap_or("");
                let same = |c| if c == '>' { c } else { ' ' };
                let begins = match line.chars().count() < 40 {
                    true => format!("\n{}", line.chars().map(same).collect::<String>()),
                    false => "\n".into(),
                };
                out.push_str(&t.replace('\n', &begins));
                left = after;
            }
        }
    }
    out.push_str(left);
    Some(out)
}

fn rendered<D: TextDecorator>(
    with: &impl Fn() -> Config<D>,
    dom: &RcDom,
    width: usize,
) -> Option<String> {
    let tree = with().dom_to_render_tree(dom).ok()?;
    with().render_to_string(tree, width).ok()
}

/// What stood between the marks, in order.
fn split(text: &str) -> Vec<String> {
    let mut all = vec![vec![]];
    for line in text.lines().map(str::trim_end) {
        match line == NEXT.to_string() {
            true => all.push(vec![]),
            // A line drawn across says nothing in a cell.
            false if line.chars().all(|c| c == '─') => {}
            false => all.last_mut().expect("never empty").push(line),
        }
    }
    all.into_iter().map(|c| c.join("\n")).collect()
}

struct Row {
    /// Each cell, the columns and the rows it spans.
    cells: Vec<(Handle, usize, usize)>,
    /// Every cell of it names its column.
    head: bool,
}

struct Table {
    node: Handle,
    parent: Handle,
    caption: Option<Handle>,
    rows: Vec<Row>,
    lays_out: bool,
}

impl Table {
    /// Its rows as lines, the texts of its caption and cells taken in order.
    fn written(&self, said: &mut impl Iterator<Item = String>) -> String {
        let mut next = || said.next().unwrap_or_default();
        let mut out = match &self.caption {
            Some(_) => next() + "\n\n",
            None => String::new(),
        };
        let texts: Vec<Vec<String>> = (self.rows.iter())
            .map(|r| r.cells.iter().map(|_| next()).collect())
            .collect();
        if texts
            .iter()
            .flatten()
            .any(|t| t.chars().count() > MOST_CELL)
        {
            let all: Vec<String> = texts
                .into_iter()
                .flatten()
                .filter(|t| !t.is_empty())
                .collect();
            return out + &all.join("\n\n");
        }
        // What a cell above says of the rows to come, by column.
        let mut above: HashMap<usize, (usize, String)> = HashMap::new();
        for (i, (row, texts)) in self.rows.iter().zip(texts).enumerate() {
            let mut line: Vec<String> = vec![];
            let mut from_above = |line: &mut Vec<String>| {
                while let Some((left, t)) = above.get_mut(&line.len()) {
                    let at = line.len();
                    line.push(t.clone());
                    *left -= 1;
                    if *left == 0 {
                        above.remove(&at);
                    }
                }
            };
            let mut below = vec![];
            for ((_, wide, high), t) in row.cells.iter().zip(texts) {
                from_above(&mut line);
                let t = t
                    .trim()
                    .replace('|', "\\|")
                    .replace("\n\n", "\n")
                    .replace('\n', "<br>");
                for k in 0..*wide {
                    let t = if k == 0 { t.clone() } else { String::new() };
                    if *high > 1 {
                        below.push((line.len(), (high - 1, t.clone())));
                    }
                    line.push(t);
                }
            }
            from_above(&mut line);
            above.extend(below);
            out.push_str(&format!("| {} |\n", line.join(" | ")));
            if i == 0 && row.head {
                out.push_str(&format!("|{}\n", "---|".repeat(line.len())));
            }
        }
        out.trim_end().to_string()
    }
}

fn named(n: &Handle, name: &str) -> bool {
    matches!(&n.data, Element { name: q, .. } if &*q.local == name)
}

fn told(n: &Handle, name: &str) -> Option<String> {
    let Element { attrs, .. } = &n.data else {
        return None;
    };
    let attrs = attrs.borrow();
    let of = attrs.iter().find(|a| &*a.name.local == name)?;
    Some(of.value.to_string())
}

/// Every table of the page, the outer one of two first.
fn tables(dom: &RcDom) -> Vec<Table> {
    let mut out: Vec<Table> = vec![];
    // What is left to look at: a node, its parent, and the table around it.
    let mut left: Vec<(Handle, Option<Handle>, Option<usize>)> =
        vec![(dom.document.clone(), None, None)];
    while let Some((n, parent, mut of)) = left.pop() {
        let heading = ["h1", "h2", "h3", "h4", "h5", "h6"]
            .iter()
            .any(|h| named(&n, h));
        let table = named(&n, "table");
        if let Some(t) = of.filter(|_| heading || table) {
            out[t].lays_out = true;
        }
        if let (true, Some(parent)) = (table, parent) {
            of = Some(out.len());
            out.push(read(&n, parent));
        }
        let children = n.children.borrow();
        left.extend(
            children
                .iter()
                .rev()
                .map(|c| (c.clone(), Some(n.clone()), of)),
        );
    }
    out
}

fn read(node: &Handle, parent: Handle) -> Table {
    let mut t = Table {
        node: node.clone(),
        parent,
        caption: None,
        rows: vec![],
        lays_out: matches!(told(node, "role").as_deref(), Some("presentation" | "none")),
    };
    for part in node.children.borrow().iter() {
        if named(part, "caption") {
            t.caption = Some(part.clone());
        }
        for row in part.children.borrow().iter().filter(|r| named(r, "tr")) {
            let span = |c: &Handle, of: &str| {
                let n = told(c, of).and_then(|s| s.trim().parse::<usize>().ok());
                n.unwrap_or(1).clamp(1, MOST_SPAN)
            };
            let children = row.children.borrow();
            let cells: Vec<_> = (children.iter())
                .filter(|c| named(c, "td") || named(c, "th"))
                .map(|c| (c.clone(), span(c, "colspan"), span(c, "rowspan")))
                .collect();
            if !cells.is_empty() {
                let head = named(part, "thead") || cells.iter().all(|c| named(&c.0, "th"));
                t.rows.push(Row { cells, head });
            }
        }
    }
    t.lays_out |= t.rows.iter().all(|r| r.cells.len() < 2);
    t
}

/// The nodes that a piece of HTML makes.
fn made<D: TextDecorator>(with: &impl Fn() -> Config<D>, html: &str) -> Option<Vec<Handle>> {
    let dom = with().parse_html(html.as_bytes()).ok()?;
    let nodes = std::mem::take(&mut *body(&dom)?.children.borrow_mut());
    Some(nodes)
}

fn body(dom: &RcDom) -> Option<Handle> {
    let html = dom.document.nth_child(1)?;
    let children = html.children.borrow();
    children.iter().find(|c| named(c, "body")).cloned()
}

fn moved(from: &Handle, to: &Handle) {
    let nodes = std::mem::take(&mut *from.children.borrow_mut());
    for n in &nodes {
        n.parent.set(Some(Rc::downgrade(to)));
    }
    to.children.borrow_mut().extend(nodes);
}

/// These nodes, where the table was.
fn put(t: &Table, nodes: Vec<Handle>) {
    let mut children = t.parent.children.borrow_mut();
    if let Some(i) = children.iter().position(|c| Rc::ptr_eq(c, &t.node)) {
        for n in &nodes {
            n.parent.set(Some(Rc::downgrade(&t.parent)));
        }
        children.splice(i..=i, nodes);
    }
}
