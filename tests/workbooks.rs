//! Files an office keeps: workbooks read cell by cell, and CSV as Excel
//! writes it in Europe. They come from outside, so what one may cost is
//! bounded before it is kept.

use leash::{seen, sheets, Program};
use std::io::Write;
use std::path::{Path, PathBuf};

fn media(name: &str) -> Vec<u8> {
    std::fs::read(Path::new("tests/files/media").join(name)).unwrap()
}

/// A program's directory, with these files in it.
fn dir(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-books-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (n, bytes) in files {
        std::fs::write(d.join(n), bytes).unwrap();
    }
    d
}

fn passes(d: &Path, src: &str) {
    std::fs::write(d.join("main.leash"), src).unwrap();
    let p = Program::load(d.join("main.leash").to_str().unwrap())
        .unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// An archive of these parts.
fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let how = zip::write::SimpleFileOptions::default();
    for (n, t) in parts {
        z.start_file(*n, how).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn ods(sheets: &str) -> Vec<u8> {
    let all = format!("<office:document-content><office:body><office:spreadsheet>{sheets}</office:spreadsheet></office:body></office:document-content>");
    zipped(&[
        ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
        ("content.xml", &all),
    ])
}

/// The workbook of `tests/files/media`, with another first sheet.
fn xlsx(rows: &str) -> Vec<u8> {
    let real = media("book.xlsx");
    let mut from = zip::ZipArchive::new(std::io::Cursor::new(&real)).unwrap();
    let mut parts = vec![];
    for i in 0..from.len() {
        let mut f = from.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut f, &mut text).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            text = format!("<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{rows}</sheetData></worksheet>");
        }
        parts.push((name, text));
    }
    let parts: Vec<_> = parts
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    zipped(&parts)
}

#[test]
fn an_empty_cell_moves_nothing_and_a_day_is_a_day() {
    // Excel writes no empty cell: what follows it is still in its own column.
    let shown = seen::office_text("book.xlsx", &media("book.xlsx")).unwrap();
    assert_eq!(
        shown,
        "Sheet \"Clients\":\n\
         Name\tPhone\tSince\tBalance\tVIP\n\
         Hélène & co\t\t2026-03-14\t1250.5\ttrue\n\
         Zoé\t06 12\t2026-03-15T09:30:00\t-3\tfalse\n\
         \n\
         Sheet \"Notes\":\n\
         a, \"b\" c\n\
         \n\
         Sheet \"Hidden\" (hidden):\n\
         secret"
    );
    let shown = seen::office_text("book.ods", &media("book.ods")).unwrap();
    assert_eq!(shown, "Sheet \"Clients\":\nName\tPhone\tCity\nZoé\t\tLyon");
}

#[test]
fn a_program_reads_the_rows_of_a_sheet() {
    let (book, one) = (media("book.xlsx"), media("book.ods"));
    let d = dir("rows", &[("book.xlsx", &book), ("one.ods", &one)]);
    passes(
        &d,
        r#"
use roles { owner }
type Client { name: Text, phone: Text?, since: Text, balance: Number, vip: Bool }
type Town { name: Text, city: Text }
main(f: Text) -> List<Client> { return Client.from_csv(sheet(f, "Clients")) }
workflow notes(f: Text) -> Text { return sheet(f, "Notes") }
workflow whole(f: Text) -> Text { return read(f) }
test "a field from the column of its name" {
  run main(f: "book.xlsx") as owner
  expect result.len == 2
  expect result.at(1).phone == none
  expect result.at(1).since == "2026-03-14"
  expect result.at(1).vip
  expect result.at(2).phone == "06 12"
  expect result.sum_by(c => c.balance) == 1247.5
}
test "its sheets" {
  run main(f: "book.xlsx") as owner
  expect sheets("book.xlsx") == ["Clients", "Notes", "Hidden"]
  expect csv_header(sheet("book.xlsx", "Notes")) == ["a, \"b\"\nc"]
}
test "a workbook of one sheet is read as it is" {
  run whole(f: "one.ods") as owner
  expect Town.from_csv(result).at(1).city == "Lyon"
}
test "which of several is not guessed" {
  run whole(f: "book.xlsx") as owner
  expect failed "`sheet(\"book.xlsx\", \"Clients\")` gives one of them"
}
test "no such sheet" {
  run notes(f: "one.ods") as owner
  expect failed "has no sheet \"Notes\": it has \"Clients\""
}
"#,
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_csv_as_excel_writes_it_in_europe() {
    // Semicolons, for the comma is in the numbers; and Windows' letters.
    let old = b"nom;ville;solde\r\nH\xe9l\xe8ne;Orl\xe9ans;12,50\r\nZo\xeb;\"Aix;P\";3\r\n";
    let marked: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain(
            "nom\tville\tsolde\r\nZoë\tAix\t3"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        )
        .collect();
    let d = dir(
        "europe",
        &[
            ("old.csv", old),
            ("new.csv", "nom;solde\nZoë;1,5".as_bytes()),
            ("marked.txt", &marked),
            ("photo.csv", b"\x89PNG\x00\x01\xff"),
        ],
    );
    passes(
        &d,
        r#"
use roles { owner }
type Client { nom: Text, ville: Text?, solde: Number }
main(f: Text) -> List<Client> { return Client.from_csv(read(f)) }
workflow told(f: Text, letters: Text) -> List<Client> { return Client.from_csv(read_as(f, letters)) }
test "in the letters the program names" {
  run told(f: "old.csv", letters: "windows-1252") as owner
  expect result.map(c => c.nom) == ["Hélène", "Zoë"]
  expect result.at(2).ville == "Aix;P"
  expect result.at(1).solde == 12.5
}
test "UTF-8 is read as UTF-8 whatever is named" {
  run told(f: "new.csv", letters: "windows-1252") as owner
  expect result.at(1).nom == "Zoë"
  expect result.at(1).solde == 1.5
}
test "UTF-16 says so itself" {
  run main(f: "marked.txt") as owner
  expect result.at(1).nom == "Zoë"
}
test "other letters are not guessed" {
  run main(f: "old.csv") as owner
  expect failed "`read_as(\"old.csv\", \"windows-1252\")`"
}
test "no such letters" {
  run told(f: "old.csv", letters: "windows") as owner
  expect failed "names no letters"
}
test "a picture is no text" {
  run told(f: "photo.csv", letters: "windows-1252") as owner
  expect failed
}
test "what stands between the fields" {
  run main(f: "new.csv") as owner
  expect csv_rows("a,b\n1;2,3") == [["1;2", "3"]]
  expect csv_rows("a;b, c;d\n1;2;3") == [["1", "2", "3"]]
  expect csv_rows("\"x;y;z\",b\n1,2") == [["1", "2"]]
  expect csv_rows("sep=|\na|b\n1|2") == [["1", "2"]]
  expect csv_header("a\tb") == ["a", "b"]
  expect csv_header("only") == ["only"]
}
"#,
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_workbook_that_says_it_is_huge_is_refused_before_it_is_kept() {
    let refused = |name: &str, bytes: &[u8], why: &str| {
        let e = sheets::text(name, bytes).unwrap_err();
        assert!(e.contains(why), "{name}: {e}");
    };
    // A few hundred bytes that stand for seventeen thousand million cells.
    refused(
        "alike.ods",
        &ods("<table:table table:name=\"A\"><table:table-row table:number-rows-repeated=\"1048576\"><table:table-cell table:number-columns-repeated=\"16384\"><text:p>x</text:p></table:table-cell></table:table-row></table:table>"),
        "holds more than 2000000 cells",
    );
    let wide: String = (1..200)
        .map(|r| {
            format!(
                "<row r=\"{r}\"><c r=\"{}{r}\"><v>1</v></c></row>",
                if r == 1 { "A" } else { "XFD" }
            )
        })
        .collect();
    refused("wide.xlsx", &xlsx(&wide), "wider than is read");
    // One that unpacks to more than it may, whatever it says of itself.
    let zeros = "0".repeat(210 * 1024 * 1024);
    refused(
        "bomb.xlsx",
        &zipped(&[("xl/workbook.xml", "<workbook/>"), ("xl/media.xml", &zeros)]),
        "unpacks to more than 200 MB",
    );
    let e = seen::office_text(
        "bomb.docx",
        &zipped(&[
            ("word/document.xml", "<w:t>a</w:t>"),
            ("word/x.xml", &zeros),
        ]),
    );
    assert!(e.unwrap_err().contains("unpacks to more than 200 MB"));
}

#[test]
fn far_apart_cells_cost_little() {
    let far = xlsx("<row r=\"1\"><c r=\"B1\"><v>1</v></c></row><row r=\"1048576\"><c r=\"D1048576\"><v>0.30000000000000004</v></c></row>");
    let sheet = &sheets::book("far.xlsx", &far, Some("Clients")).unwrap()[0];
    // From the first column that holds something; no line for an empty row.
    assert_eq!(sheet.rows, [vec!["1"], vec!["", "", "0.3"]]);
    // Spaces are written as their count, which may be any.
    let spaces = "<text:s text:c=\"4000000000\"/>".repeat(50);
    let one = ods(&format!("<table:table table:name=\"A\"><table:table-row><table:table-cell><text:p>a{spaces}b</text:p></table:table-cell></table:table-row></table:table>"));
    let sheet = &sheets::book("one.ods", &one, None).unwrap()[0];
    assert!(sheet.rows[0][0].len() < 100_000);
}

#[test]
fn an_open_document_cell_says_what_it_holds() {
    let book = ods(
        "<style:style style:name=\"off\"><style:table-properties table:display=\"false\"/></style:style>\
         <table:table table:name=\"A &amp; B\"><table:table-row>\
         <table:table-cell office:value-type=\"date\" office:date-value=\"2026-03-14\"><text:p>14 mars</text:p></table:table-cell>\
         <table:table-cell office:value-type=\"date\" office:date-value=\"2026-03-14T09:30:00\"><text:p>x</text:p></table:table-cell>\
         <table:table-cell office:value-type=\"currency\" office:value=\"12.5\"><text:p>12,50 €</text:p></table:table-cell>\
         <table:table-cell office:value-type=\"boolean\" office:boolean-value=\"true\"><text:p>VRAI</text:p></table:table-cell>\
         <table:table-cell office:value-type=\"time\" office:time-value=\"PT09H05M00S\"><text:p>9:05</text:p></table:table-cell>\
         <table:table-cell table:number-columns-repeated=\"2\"/>\
         <table:table-cell office:value-type=\"string\"><office:annotation><text:p>a remark</text:p></office:annotation><text:p>a &lt; <text:span>b</text:span></text:p><text:p>c&#233;</text:p></table:table-cell>\
         </table:table-row>\
         <table:table-row table:number-rows-repeated=\"3\"><table:table-cell table:number-columns-repeated=\"1024\"/></table:table-row>\
         <table:table-row table:number-rows-repeated=\"2\"><table:table-cell><text:p>same</text:p></table:table-cell></table:table-row>\
         </table:table><table:table table:name=\"Off\" table:style-name=\"off\"/>",
    );
    let all = sheets::book("b.ods", &book, None).unwrap();
    assert_eq!(all[0].name, "A & B");
    assert_eq!(
        all[0].rows[0],
        [
            "2026-03-14",
            "2026-03-14T09:30:00",
            "12.5",
            "true",
            "09:05:00",
            "",
            "",
            "a < b\ncé"
        ]
    );
    assert_eq!(all[0].rows[1..], [["same"], ["same"]]);
    assert!(all[1].hidden && all[1].rows.is_empty(), "{:?}", all[1]);
}
