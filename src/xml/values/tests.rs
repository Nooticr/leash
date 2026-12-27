use super::*;
use serde_json::json;

fn types() -> File {
    let src = r#"
type Line { sku: Text  qty: Int  price: Money? }
type Order { id: Text  lines: List<Line>  note: Text?  paid: Bool?  total: Money }
type Weight { unit: Text  text: Number }
type Box { weight: Weight  extra: Json?  by: Map<Text, Int> }
type Kind = "small" | "large"
type Its { kind: Kind  order_id: Int }
type Lines { line: List<Line> }
type Wrong { lines: List<Its> }
main() -> Int { return 1 }
"#;
    crate::parser::parse_file(src).unwrap()
}

fn as_a(ty: &str, text: &str) -> Result<Value, String> {
    of_type(text, &Type::Named(ty.into()), &types())
}

#[test]
fn a_value_is_written() {
    let one = |v: Value| written("order", &v).unwrap();
    assert_eq!(
        one(json!({"@id": 7, "line": [{"sku": "A & B", "qty": 2}, {"sku": "<c>", "qty": 1.5}], "gone": null, "ok": true})),
        "<order id=\"7\"><line><sku>A &amp; B</sku><qty>2</qty></line><line><sku>&lt;c&gt;</sku><qty>1.5</qty></line><ok>true</ok></order>"
    );
    assert_eq!(
        one(json!({"@unit": "k\"g\n", "#text": 12})),
        "<order unit=\"k&quot;g&#10;\">12</order>"
    );
    assert_eq!(
        one(json!({"total": {"money": "18.50", "currency": "EUR"}})),
        "<order><total>18.50 EUR</total></order>"
    );
    assert_eq!(one(json!({})), "<order/>");
    assert_eq!(one(json!(null)), "<order/>");
    assert_eq!(one(json!("a")), "<order>a</order>");
    assert_eq!(
        one(json!({"a": "", "b": [], "c": {"@x": null}})),
        "<order><a/><c/></order>"
    );
    assert_eq!(
        document("soap:Envelope", &json!({"@xmlns:soap": "http://schemas.xmlsoap.org/soap/envelope/", "soap:Body": {}})).unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body/></soap:Envelope>"
    );
}

#[test]
fn what_xml_cannot_hold_is_refused() {
    let no = |v: Value| written("order", &v).unwrap_err();
    assert!(no(json!([1])).contains("a list is written as one element for each item"));
    assert!(no(json!({"a": [[1]]})).contains("a list right inside a list"));
    assert!(no(json!({"a b": 1})).contains("is no name of an element"));
    assert!(no(json!({"@a b": 1})).contains("in `order`:"));
    assert!(no(json!({"": 1})).contains("is no name of an element"));
    assert!(no(json!({"><script>": 1})).contains("is no name"));
    assert!(no(json!({"a": "x\u{1}"})).contains("U+0001"));
    assert!(no(json!({"@a": {"b": 1}})).contains("is an attribute"));
    assert!(no(json!({"#text": [1, 2]})).contains("is its words"));
    let mut deep = json!(1);
    for _ in 0..DEEP {
        deep = json!({"a": deep});
    }
    assert!(no(deep).contains("elements deep"));
}

#[test]
fn a_document_is_read_by_its_type() {
    let text = r#"<?xml version="1.0"?>
<!DOCTYPE order [ <!ENTITY big "a lot"> ]>
<!-- an order -->
<o:order xmlns:o="urn:orders" id="A-7">
  <o:lines><sku>a &amp; b</sku><qty> 2 </qty><price currency="EUR">3.5</price></o:lines>
  <o:lines sku="c" qty="1"/>
  <note><![CDATA[<b>soon</b>]]> &#8212; now</note>
  <total>18.50 EUR</total>
</o:order>
"#;
    assert_eq!(
        as_a("Order", text).unwrap(),
        json!({"id": "A-7", "lines": [
            {"sku": "a & b", "qty": 2, "price": {"money": "3.50", "currency": "EUR"}},
            {"sku": "c", "qty": 1, "price": null}],
            "note": "<b>soon</b> — now", "paid": null, "total": {"money": "18.50", "currency": "EUR"}})
    );
    assert_eq!(
        as_a("Box", "<b><weight unit='kg'>1.5</weight><by><x>1</x><y>2</y></by><extra a='1'><c/><c>2</c></extra></b>").unwrap(),
        json!({"weight": {"unit": "kg", "text": 1.5}, "extra": {"@a": "1", "c": ["", "2"]}, "by": {"x": 1, "y": 2}})
    );
    assert_eq!(
        as_a(
            "Its",
            "<a><kind>large</kind><x:order-id xmlns:x='u'>4</x:order-id></a>"
        )
        .unwrap(),
        json!({"kind": "large", "order_id": 4})
    );
    let lines = Type::List(Box::new(Type::Named("Line".into())));
    assert_eq!(
        of_type(
            "<all n='1'><line><sku>a</sku><qty>1</qty></line></all>",
            &lines,
            &types()
        )
        .unwrap(),
        json!([{"sku": "a", "qty": 1, "price": null}])
    );
    assert_eq!(of_type("<all/>", &lines, &types()).unwrap(), json!([]));
    assert_eq!(
        of_type("<n> 3 </n>", &Type::Int, &types()).unwrap(),
        json!(3)
    );
    assert_eq!(
        as_a(
            "Line",
            "<l xmlns:xsi='u'><sku/><qty>1</qty><price xsi:nil='true'/></l>"
        )
        .unwrap(),
        json!({"sku": "", "qty": 1, "price": null})
    );
}

#[test]
fn what_is_not_of_the_type_is_said() {
    let no = |ty: &str, text: &str| as_a(ty, text).unwrap_err();
    let line = |inside: &str| no("Line", &format!("<line n='1'>{inside}</line>"));
    assert_eq!(
        line("<sku>a</sku>"),
        "`<line>` has no `qty`, as an element or as an attribute: it holds `<sku>`, `n=`"
    );
    assert_eq!(
        line("<sku>a</sku><qty>two</qty>"),
        "`<qty>`: `two` is not a whole number"
    );
    assert!(line("<sku>a</sku><qty>1</qty><qty>2</qty>")
        .contains("holds `<qty>` 2 times, and `qty` is one"));
    assert!(line("<sku><b>a</b></sku><qty>1</qty>").contains("`<sku>` holds elements (`<b>`)"));
    assert!(no("Its", "<a order_id='1'><kind>huge</kind></a>").contains("huge"));
    // One element around the items, where the type says each.
    let why = no(
        "Order",
        "<o id='1'><lines><line><sku>a</sku><qty>1</qty></line></lines><total>1 EUR</total></o>",
    );
    assert!(
        why.contains("a type of its own: `type Its { line: List<…> }`"),
        "{why}"
    );
    let lines = Type::List(Box::new(Type::Named("Line".into())));
    let why = of_type("<f><title/><line/></f>", &lines, &types()).unwrap_err();
    assert!(why.contains("of several names"), "{why}");
}

#[test]
fn what_is_no_document_is_refused() {
    let no = |text: &str| of_type(text, &Type::Json, &types()).unwrap_err();
    for (text, why) in [
        ("", "holds no element"),
        ("hello", "words outside its elements"),
        ("<a>", "`<a>` is not closed"),
        ("<a><b></a>", "line 1"),
        ("<a></a><b/>", "here a second begins"),
        ("<a/>x", "words outside"),
        ("</a>", "line 1"),
        (
            "<a>&big;</a>",
            "`&big;` is an entity that is not known here",
        ),
        ("<a b='&big;'/>", "not known here"),
        ("<a>1 & 2</a>", "line 1"),
        ("<a b='1' b='2'/>", "says `b` twice"),
        ("<a\n\n b=1/>", "attribute"),
        ("<a>\n\n<1/></a>", "line 3"),
        ("{\"a\": 1}", "words outside"),
    ] {
        let said = no(text);
        assert!(said.contains(why), "{text}: {said}");
        assert!(said.starts_with("the text is not XML"), "{text}: {said}");
    }
    let deep = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
    assert!(of_type(&deep(DEEP), &Type::Json, &types()).is_ok());
    assert!(no(&deep(DEEP + 1)).contains("elements deep"));
    assert!(no(&"<a>".repeat(500_000)).contains("elements deep"));
}

/// Of a document of many attributes, or many elements of one name, each is
/// looked at once.
#[test]
fn a_long_document_takes_no_longer_than_it_is() {
    let many: String = (0..200_000).map(|i| format!(" a{i}='1'")).collect();
    let items = "<i>1</i>".repeat(200_000);
    let begun = std::time::Instant::now();
    let v = of_type(&format!("<a{many}>{items}</a>"), &Type::Json, &types()).unwrap();
    assert_eq!(v["a"]["i"].as_array().unwrap().len(), 200_000);
    assert!(begun.elapsed().as_secs() < 20, "{:?}", begun.elapsed());
}

/// What is written is read back as it was, as a `Json`, where all of its
/// plain values are texts.
#[test]
fn written_and_read_again() {
    let mut seed = 7u64;
    let mut next = move |n: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    fn text(next: &mut impl FnMut(u64) -> u64) -> String {
        let of = [
            "a", "&", "<", ">", "\"", "'", "é", "]]>", "\n", "\t", " ", "&amp;", "😀", "\r", "x",
        ];
        let made: String = (0..next(6))
            .map(|_| of[next(of.len() as u64) as usize])
            .collect();
        format!("k{made}k")
    }
    fn value(next: &mut impl FnMut(u64) -> u64, deep: usize) -> Value {
        let mut out = Map::new();
        for _ in 0..next(4) {
            let name = ["a", "b:c", "d-e", "_f", "é1"][next(5) as usize].to_string();
            let v = match next(4) {
                0 if deep < 5 => value(next, deep + 1),
                1 if deep < 5 => {
                    Value::Array((0..2 + next(2)).map(|_| value(next, deep + 1)).collect())
                }
                _ => Value::from(text(next)),
            };
            out.insert(name, v);
        }
        if next(3) == 0 {
            out.insert("@k".into(), Value::from(text(next)));
        }
        match out.is_empty() {
            true => Value::from(text(next)),
            false => Value::Object(out),
        }
    }
    for _ in 0..3000 {
        let v = value(&mut next, 0);
        let said = document("root", &v).unwrap();
        // Attributes come first in what is read.
        let read = of_type(&said, &Type::Json, &types()).unwrap();
        assert_eq!(read, json!({"root": v}), "{said}");
    }
}
