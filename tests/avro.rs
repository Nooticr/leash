//! Avro against another library: each line of a file is a schema it was
//! written by, one it is read by, the bytes and what they are.
//!
//!   LEASH_AVRO_CASES=cases.jsonl LEASH_AVRO_OUT=out.jsonl cargo test --test avro -- --ignored

use leash::avro::{read, told, Schema};
use serde_json::{json, Value};

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

#[test]
#[ignore = "needs a file of cases written by another library: LEASH_AVRO_CASES"]
fn the_same_as_another_library() {
    let of = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let cases = std::fs::read_to_string(of("LEASH_AVRO_CASES")).unwrap();
    let mut out = String::new();
    let (mut n, mut odd) = (0, 0);
    for l in cases.lines() {
        let c: Value = serde_json::from_str(l).unwrap();
        n += 1;
        let writer = Schema::of(&c["writer"]).unwrap_or_else(|e| panic!("{e}: {}", c["writer"]));
        let reader = Schema::of(&c["reader"]).unwrap_or_else(|e| panic!("{e}: {}", c["reader"]));
        let got = read(&writer, &reader, &unhex(c["bytes"].as_str().unwrap()));
        let same = match (&got, c.get("value")) {
            (Ok(v), Some(want)) => v == want,
            (Err(_), None) => true,
            _ => false,
        };
        if !same {
            odd += 1;
            if odd < 6 {
                println!("{}\n  read as {got:?}\n  and is  {:?}\n", c, c.get("value"));
            }
        }
        // What this writes is for the other library to read.
        if let (Some(v), true) = (c.get("value"), c["writer"] == c["reader"]) {
            let b = writer.encoded(v).map_err(told);
            let b = b.map_or_else(|e| json!({ "error": e }), |b| json!(hex(&b)));
            out.push_str(&format!(
                "{}\n",
                json!({"n": n, "bytes": b, "sum": format!("{:016x}", writer.sum())})
            ));
        }
    }
    std::fs::write(of("LEASH_AVRO_OUT"), out).unwrap();
    println!("{n} cases, {odd} read otherwise");
    assert_eq!(odd, 0);
}
