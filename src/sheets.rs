//! Workbooks: Excel's `.xlsx` and OpenDocument's `.ods`, read cell by cell.
//!
//! A cell is put where the file says it is: an empty one is not written in
//! the file, and what comes after it still stands under its own column. A day
//! is told as a day, not as the number Excel keeps of it.
//!
//! These files come from outside. What one unpacks to, and how many cells it
//! holds, is counted before it is kept: a file of a kilobyte can say that it
//! holds ten thousand million of them.

use calamine::{DataRef, ExcelDateTime, ExcelDateTimeType, Reader, SheetVisible, Xlsx};
use std::collections::BTreeMap;
use std::io::{Cursor, Read};

/// What the parts of an office file may weigh once unpacked, together.
const MOST_UNPACKED: u64 = 200 * 1024 * 1024;
/// The cells that hold something, in all the sheets that are read.
const MOST_CELLS: usize = 2_000_000;
/// How long the text of the sheets may be, and the spaces of one cell.
const MOST_TEXT: usize = 100_000_000;
const MOST_CELL: usize = 32_767;

/// A sheet: its name, whether Excel hides it, and its rows, each as long as
/// its last cell that holds something. A row with nothing in it is left out.
#[derive(Debug, PartialEq)]
pub struct Sheet {
    pub name: String,
    pub hidden: bool,
    pub rows: Vec<Vec<String>>,
}

/// Whether these bytes are a workbook this module reads.
pub fn is_book(bytes: &[u8]) -> bool {
    kind(bytes).is_some()
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Excel,
    Open,
}

fn kind(bytes: &[u8]) -> Option<Kind> {
    if !bytes.starts_with(b"PK\x03\x04") {
        return None;
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    if zip.by_name("xl/workbook.xml").is_ok() {
        return Some(Kind::Excel);
    }
    let mut mime = String::new();
    zip.by_name("mimetype")
        .ok()?
        .take(200)
        .read_to_string(&mut mime)
        .ok()?;
    mime.trim()
        .starts_with("application/vnd.oasis.opendocument.spreadsheet")
        .then_some(Kind::Open)
}

/// Unpacks an office file into nothing, to know what it weighs: what an
/// archive says of its own size may not be so.
pub fn weighed(name: &str, bytes: &[u8]) -> Result<(), String> {
    let no = |e: &dyn std::fmt::Display| format!("`{name}`: not an office file ({e})");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| no(&e))?;
    let mut left = MOST_UNPACKED;
    for i in 0..zip.len() {
        let part = zip.by_index(i).map_err(|e| no(&e))?;
        let n =
            std::io::copy(&mut part.take(left + 1), &mut std::io::sink()).map_err(|e| no(&e))?;
        left = left.checked_sub(n).ok_or_else(|| {
            format!(
                "`{name}` unpacks to more than {} MB: more than is read of an office file",
                MOST_UNPACKED / (1024 * 1024)
            )
        })?;
    }
    Ok(())
}

/// The sheets of a workbook, in its order: all of them, or the one named.
pub fn book(name: &str, bytes: &[u8], only: Option<&str>) -> Result<Vec<Sheet>, String> {
    let kind = kind(bytes).ok_or_else(|| {
        format!("`{name}` is not a workbook: Excel's .xlsx and OpenDocument's .ods are read")
    })?;
    weighed(name, bytes)?;
    // A file the reader cannot follow ends in an error, not in a stopped run.
    let read = std::panic::catch_unwind(|| match kind {
        Kind::Excel => excel(bytes, only),
        Kind::Open => open(bytes, only),
    });
    match read {
        Ok(r) => r.map_err(|e| format!("`{name}`: {e}")),
        Err(_) => Err(format!("`{name}`: the workbook could not be read")),
    }
}

/// The names of a workbook's sheets, in its order.
pub fn names(name: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    // No sheet has an empty name: none is read further than its name.
    Ok(book(name, bytes, Some(""))?
        .into_iter()
        .map(|s| s.name)
        .collect())
}

/// One sheet as CSV text; the only one there is where none is named.
pub fn csv(name: &str, bytes: &[u8], which: Option<&str>) -> Result<String, String> {
    let said = |of: &[String]| {
        let all: Vec<String> = of.iter().map(|n| format!("\"{n}\"")).collect();
        all.join(", ")
    };
    let all = names(name, bytes)?;
    let which = match (which, all.as_slice()) {
        (Some(w), _) if all.iter().any(|n| n == w) => w.to_string(),
        (Some(w), _) => {
            return Err(format!("`{name}` has no sheet \"{w}\": it has {}", said(&all)))
        }
        (None, [one]) => one.clone(),
        (None, []) => return Err(format!("`{name}` has no sheet")),
        (None, several) => {
            return Err(format!(
                "`{name}` is a workbook of {} sheets ({}): `sheet(\"{name}\", \"{}\")` gives one of them",
                several.len(),
                said(several),
                several[0]
            ))
        }
    };
    let sheets = book(name, bytes, Some(&which))?;
    let rows = sheets.into_iter().find(|s| s.name == which);
    let rows = rows.map(|s| s.rows).unwrap_or_default();
    let mut out = String::new();
    for row in &rows {
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            // A cell with a space at its edge is quoted too: an unquoted
            // field is read without it.
            if cell.contains([',', ';', '\t', '"', '\n', '\r']) || cell.trim() != cell {
                out.push('"');
                out.push_str(&cell.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(cell);
            }
        }
        out.push('\n');
    }
    Ok(out)
}

/// The whole workbook as a model is shown it: a sheet after the other, under
/// its name, a row a line, the cells apart by tabs.
pub fn text(name: &str, bytes: &[u8]) -> Result<String, String> {
    let mut out = String::new();
    for s in book(name, bytes, None)? {
        if !out.is_empty() {
            out.push('\n');
        }
        let hidden = if s.hidden { " (hidden)" } else { "" };
        out.push_str(&format!("Sheet \"{}\"{hidden}:\n", s.name));
        for row in &s.rows {
            // A break inside a cell would begin a row that is not there.
            let cells: Vec<String> = row
                .iter()
                .map(|c| c.replace(['\t', '\n', '\r'], " "))
                .collect();
            out.push_str(&cells.join("\t"));
            out.push('\n');
        }
    }
    Ok(out.trim_end().to_string())
}

/// The cells of a sheet that hold something, by row and column, and how much
/// of what may be kept is left.
struct Cells<'a> {
    at: BTreeMap<(u32, u32), String>,
    left: &'a mut (usize, usize),
}

impl Cells<'_> {
    fn put(&mut self, row: u32, col: u32, text: String) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        let (cells, letters) = &mut self.left;
        *cells = cells
            .checked_sub(1)
            .ok_or_else(|| format!("holds more than {MOST_CELLS} cells: more than is read"))?;
        *letters = letters
            .checked_sub(text.len())
            .ok_or("holds more text than is read of a workbook")?;
        self.at.insert((row, col), text);
        Ok(())
    }

    /// The rows, from the first column that holds something. The empty cells
    /// between two that do are counted as text: a row may name its last
    /// column and no other, ten thousand times over.
    fn rows(self) -> Result<Vec<Vec<String>>, String> {
        let first = self.at.keys().map(|k| k.1).min().unwrap_or(0);
        let mut rows: Vec<Vec<String>> = vec![];
        let mut now = None;
        for ((r, c), text) in self.at {
            if now != Some(r) {
                now = Some(r);
                rows.push(vec![]);
            }
            let row = rows.last_mut().expect("a row was just begun");
            let empty = (c - first) as usize - row.len();
            self.left.0 =
                self.left.0.checked_sub(empty).ok_or_else(|| {
                    format!("is wider than is read: more than {MOST_CELLS} cells")
                })?;
            row.resize(row.len() + empty, String::new());
            row.push(text);
        }
        Ok(rows)
    }
}

fn excel(bytes: &[u8], only: Option<&str>) -> Result<Vec<Sheet>, String> {
    let no = |e: calamine::XlsxError| format!("the workbook could not be read: {e}");
    let mut book: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(no)?;
    let mut left = (MOST_CELLS, MOST_TEXT);
    let mut out = vec![];
    for s in book.sheets_metadata().to_vec() {
        let mut cells = Cells {
            at: BTreeMap::new(),
            left: &mut left,
        };
        // A sheet that is a chart has no cells.
        let grid = matches!(s.typ, calamine::SheetType::WorkSheet);
        if grid && only.is_none_or(|o| o == s.name) {
            let mut reader = book.worksheet_cells_reader(&s.name).map_err(no)?;
            while let Some(cell) = reader.next_cell().map_err(no)? {
                let (row, col) = cell.get_position();
                cells.put(row, col, said(cell.get_value()))?;
            }
        }
        out.push(Sheet {
            hidden: !matches!(s.visible, SheetVisible::Visible),
            name: s.name,
            rows: cells.rows()?,
        });
    }
    Ok(out)
}

/// A cell as text.
fn said(v: &DataRef) -> String {
    match v {
        DataRef::Empty => String::new(),
        DataRef::Int(n) => n.to_string(),
        DataRef::Float(n) => number(*n),
        DataRef::String(s) => s.clone(),
        DataRef::SharedString(s) => s.to_string(),
        DataRef::Bool(b) => b.to_string(),
        DataRef::DateTime(d) => moment(d),
        DataRef::DateTimeIso(s) => day(s),
        DataRef::DurationIso(s) => s.clone(),
        DataRef::Error(e) => e.to_string(),
    }
}

/// A number as Excel shows it whole: to fifteen figures, which is what it
/// keeps (`0.1 + 0.2` is `0.3`).
fn number(n: f64) -> String {
    let n: f64 = format!("{n:.14e}").parse().unwrap_or(n);
    // Zero below zero is zero.
    format!("{}", if n == 0.0 { 0.0 } else { n })
}

/// `2026-03-14`, `2026-03-14T09:30:00`, `09:30:00`, and a length of time
/// `26:30:00`.
fn moment(d: &ExcelDateTime) -> String {
    let all = (d.as_f64() * 86400.0).round();
    if !all.is_finite() || all < 0.0 {
        return number(d.as_f64());
    }
    let s = all as u64;
    let clock = |h: u64| format!("{h:02}:{:02}:{:02}", s / 60 % 60, s % 60);
    if d.is_duration() || s < 86400 {
        return clock(s / 3600);
    }
    // Rounded to the second, and a hair over, so that it is not the one before.
    // Days are counted from 1900, or from 1904 on an old Mac.
    let from = |at: f64, old: bool| ExcelDateTime::new(at, ExcelDateTimeType::DateTime, old);
    let old = *d == from(d.as_f64(), true);
    let sharp = from((all + 0.01) / 86400.0, old);
    let (y, m, dd, ..) = sharp.to_ymd_hms_milli();
    match s % 86400 {
        0 => format!("{y:04}-{m:02}-{dd:02}"),
        _ => format!("{y:04}-{m:02}-{dd:02}T{}", clock(s / 3600 % 24)),
    }
}

/// A day written in full as a moment at midnight is a day.
fn day(s: &str) -> String {
    let s = s.split_once('.').map_or(s, |(whole, _)| whole);
    s.strip_suffix("T00:00:00").unwrap_or(s).to_string()
}

// ------------------------------------------------------------ OpenDocument

fn open(bytes: &[u8], only: Option<&str>) -> Result<Vec<Sheet>, String> {
    use quick_xml::events::Event;
    let no = |e: &dyn std::fmt::Display| format!("the workbook could not be read: {e}");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| no(&e))?;
    let part = zip.by_name("content.xml").map_err(|e| no(&e))?;
    let mut xml = quick_xml::Reader::from_reader(std::io::BufReader::new(part));
    let mut buf = vec![];
    let mut left = (MOST_CELLS, MOST_TEXT);
    let mut out: Vec<Sheet> = vec![];
    // The styles of tables that are not shown.
    let (mut style, mut unseen) = (String::new(), vec![]);
    // The sheet being read, and where it stands.
    let mut cells: Option<Cells> = None;
    let (mut row, mut col) = (0u32, 0u32);
    // The rows alike, and how the cells of this one were written.
    let mut alike = 1u32;
    let mut this_row: Vec<(u32, u32, String)> = vec![];
    // The cell being read: how many alike, its value, its paragraphs.
    let (mut same, mut value, mut words) = (1u32, None::<String>, String::new());
    let (mut in_cell, mut paragraph, mut aside) = (false, 0u32, 0u32);
    loop {
        let event = xml.read_event_into(&mut buf).map_err(|e| no(&e))?;
        let empty = matches!(event, Event::Empty(_));
        match &event {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => {
                let attr = |n: &str| -> Option<String> {
                    let a = e.attributes().flatten().find(|a| a.key.as_ref() == n)?;
                    Some(crate::seen::unescape(&a.value))
                };
                let times = |n: &str| {
                    attr(n)
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(1)
                        .max(1)
                };
                match e.name().as_ref() {
                    "style:style" => style = attr("style:name").unwrap_or_default(),
                    "style:table-properties"
                        if attr("table:display").as_deref() == Some("false") =>
                    {
                        unseen.push(style.clone())
                    }
                    // A table inside a cell is not one of the workbook's.
                    "table:table" if cells.is_none() => {
                        let name = attr("table:name").unwrap_or_default();
                        let hidden = attr("table:style-name").is_some_and(|s| unseen.contains(&s));
                        out.push(Sheet {
                            name,
                            hidden,
                            rows: vec![],
                        });
                        (row, col) = (0, 0);
                        cells = Some(Cells {
                            at: BTreeMap::new(),
                            left: &mut left,
                        });
                        if empty {
                            cells = None;
                        }
                    }
                    "table:table-row" if !in_cell => {
                        alike = times("table:number-rows-repeated");
                        col = 0;
                        this_row.clear();
                        if empty {
                            row = row.saturating_add(alike);
                        }
                    }
                    "table:table-cell" | "table:covered-table-cell" if !in_cell => {
                        same = times("table:number-columns-repeated");
                        value = match attr("office:value-type").as_deref() {
                            Some("date") => attr("office:date-value").map(|d| day(&d)),
                            Some("boolean") => attr("office:boolean-value"),
                            Some("time") => attr("office:time-value").map(|t| length(&t)),
                            Some("float" | "currency" | "percentage") => {
                                attr("office:value").map(|v| v.parse().map(number).unwrap_or(v))
                            }
                            _ => None,
                        };
                        words.clear();
                        (in_cell, paragraph, aside) = (!empty, 0, 0);
                        if empty {
                            col = col.saturating_add(same);
                        }
                    }
                    // A remark written on a cell is not what the cell says.
                    "office:annotation" if in_cell && !empty => aside += 1,
                    "text:p" | "text:h" if in_cell && aside == 0 => {
                        if paragraph > 0 {
                            words.push('\n');
                        }
                        paragraph += 1;
                    }
                    "text:s" if in_cell && aside == 0 => {
                        let n = attr("text:c")
                            .and_then(|v| v.parse::<usize>().ok())
                            .unwrap_or(1);
                        // A run of spaces is written as its count, which may be any.
                        if words.len() < MOST_CELL {
                            words.push_str(&" ".repeat(n.min(MOST_CELL)));
                        }
                    }
                    "text:tab" if in_cell && aside == 0 => words.push('\t'),
                    "text:line-break" if in_cell && aside == 0 => words.push('\n'),
                    _ => {}
                }
            }
            Event::Text(t) if in_cell && aside == 0 && paragraph > 0 => {
                words.push_str(t);
            }
            Event::GeneralRef(r) if in_cell && aside == 0 && paragraph > 0 => {
                words.push_str(&crate::seen::unescape(&format!("&{};", &**r)));
            }
            Event::CData(t) if in_cell && aside == 0 && paragraph > 0 => {
                words.push_str(t);
            }
            Event::End(e) => match e.name().as_ref() {
                "office:annotation" if aside > 0 => aside -= 1,
                "table:table-cell" | "table:covered-table-cell" if in_cell && aside == 0 => {
                    in_cell = false;
                    let text = value.take().unwrap_or_else(|| std::mem::take(&mut words));
                    let wanted = out.last().is_some_and(|s| only.is_none_or(|o| o == s.name));
                    if !text.is_empty() && wanted && cells.is_some() {
                        this_row.push((col, same, text));
                    }
                    col = col.saturating_add(same);
                }
                "table:table-row" if !in_cell => {
                    if let Some(cells) = cells.as_mut().filter(|_| !this_row.is_empty()) {
                        for r in 0..alike {
                            for (from, n, text) in &this_row {
                                for c in 0..*n {
                                    let at = (row.saturating_add(r), from.saturating_add(c));
                                    cells.put(at.0, at.1, text.clone())?;
                                }
                            }
                        }
                    }
                    row = row.saturating_add(alike);
                }
                "table:table" if !in_cell => {
                    if let (Some(cells), Some(sheet)) = (cells.take(), out.last_mut()) {
                        sheet.rows = cells.rows()?;
                    }
                }
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

/// `PT09H30M00S` as `09:30:00`; anything else as it is written.
fn length(t: &str) -> String {
    let parts = || {
        let (h, rest) = t.strip_prefix("PT")?.split_once('H')?;
        let (m, s) = rest.split_once('M')?;
        let s = s.strip_suffix('S')?.split(['.', ',']).next()?;
        let two = |x: &str| x.parse::<u32>().ok().map(|n| format!("{n:02}"));
        Some(format!("{}:{}:{}", two(h)?, two(m)?, two(s)?))
    };
    parts().unwrap_or_else(|| t.to_string())
}
