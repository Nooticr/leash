//! Amounts of money with their currency (SPEC §2, *Money*): written in a
//! program, worked out exactly, and held to the limits of the policy.

use leash::Program;

/// What `leash check` says of a program.
fn said(src: &str) -> String {
    match Program::parse(src) {
        Err(e) => e.join("\n"),
        Ok(_) => String::new(),
    }
}

/// Every test of a program, played: the names of those that failed, and why.
fn failed(src: &str) -> Vec<String> {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty(), "the program has no test");
    reports
        .into_iter()
        .filter(|r| !r.failures.is_empty())
        .map(|r| format!("{}: {}", r.name, r.failures.join("; ")))
        .collect()
}

/// What an expression is, written into a text by a program.
fn worth(e: &str) -> String {
    let src = format!("workflow main() -> Text {{\n  return \"{{{e}}}\"\n}}\n");
    let p = Program::parse(&src).unwrap_or_else(|m| panic!("{e}: {}", m.join("\n")));
    let run = leash::Engine::new(&p, leash::host::NoHost)
        .run(None, &serde_json::json!({}), &serde_json::json!({}), "")
        .unwrap();
    match run.outcome {
        leash::Outcome::Done(v) => v.as_str().unwrap_or_default().to_string(),
        other => format!("{other:?}"),
    }
}

#[test]
fn an_amount_is_worked_out_exactly() {
    for (e, gives) in [
        ("18.50 EUR", "18.50 EUR"),
        ("18.5 EUR + 2 EUR * 3", "24.50 EUR"),
        ("3 * 0.10 USD - 0.30 USD", "0.00 USD"),
        ("-(5 EUR)", "-5.00 EUR"),
        ("1500 JPY", "1500 JPY"),
        ("(1500 JPY).minor", "1500"),
        ("(18.50 EUR).minor", "1850"),
        ("(1.234 KWD).minor", "1234"),
        ("(1500 JPY).converted(\"0.0061\", \"EUR\")", "9.15 EUR"),
        ("(19.99 EUR).times(\"0.20\")", "4.00 EUR"),
        ("(1234567.8 EUR).grouped", "1,234,567.80 EUR"),
        ("(3 EUR).max(4 EUR)", "4.00 EUR"),
        ("(-3 EUR).abs", "3.00 EUR"),
        ("money(5, \"KWD\")", "0.005 KWD"),
        ("money_in(\"1 060,50 €\", \"EUR\") ?? 0 EUR", "1060.50 EUR"),
        ("money_in(\"1 060,50\", \"JPY\") ?? 0 JPY", "0 JPY"),
        ("5 EUR == 5.00 EUR", "true"),
        ("5 EUR == 5 USD", "false"),
        ("5 EUR >= 5.01 EUR", "false"),
        (
            "(10 EUR).shares(3).map(s => s.amount).join(\" \")",
            "3.34 3.33 3.33",
        ),
        (
            "[3 EUR, 1 EUR, 2 EUR].sort.map(s => s.minor).join(\" \")",
            "100 200 300",
        ),
        ("[3 EUR, 1 EUR].sum ?? 0 EUR", "4.00 EUR"),
        ("[3 EUR, 1 EUR].min ?? 0 EUR", "1.00 EUR"),
        ("[1, 2].sum_by(n => 1.5 USD * n) ?? 0 USD", "4.50 USD"),
        ("[1, 3, 2].max_by(n => 1.5 USD * n) ?? 0", "3"),
        ("\"a\" + \"{2 EUR}\"", "a2.00 EUR"),
    ] {
        assert_eq!(worth(e), gives, "{e}");
    }
}

#[test]
fn an_arm_of_an_enum_named_like_a_currency_is_an_arm() {
    let src = "enum Coin { USD  EUR }\nfn rank(c: Coin) -> Int = match c { USD => 2  EUR => 3 }\nworkflow main() -> Int { return rank(EUR) }\ntest \"t\" { run main()  expect done  expect result == 3 }\n";
    assert_eq!(failed(src), Vec::<String>::new());
}

#[test]
fn a_type_the_program_names_money_is_its_own() {
    let src = "type Money { cents: Int }\nfn twice(m: Money) -> Int = m.cents * 2\nworkflow main() -> Int { return twice(Money { cents: 4 }) }\ntest \"t\" { run main()  expect done  expect result == 8 }\n";
    assert_eq!(failed(src), Vec::<String>::new());
}

/// What only an amount is asked may still name a program's own methods, as
/// it could before there were amounts; not on `Money` itself.
#[test]
fn a_programs_methods_keep_their_names() {
    let src = r#"
type Fund { shares: Int  amount: Int }
impl Fund {
  fn times(self, n: Int) -> Int = self.amount * n
  fn currency(self) -> Text = "EUR"
  fn converted(self, a: Int, b: Int) -> Int = a + b + self.shares
}
trait Priced { fn grouped(self) -> Text }
impl Priced for Fund { fn grouped(self) -> Text = "{self.amount}" }
impl Money { fn doubled(self) -> Money = self * 2 }
workflow main() -> Text {
  let f = Fund { shares: 3, amount: 5 }
  return "{f.times(2)} {f.currency()} {f.converted(1, 2)} {f.grouped()} {f.shares} {f.amount} {(2 EUR).doubled()}"
}
test "t" { run main()  expect done  expect result == "10 EUR 6 5 3 5 4.00 EUR" }
"#;
    assert_eq!(failed(src), Vec::<String>::new());
    let got = said("impl Money { fn times(self, n: Int) -> Money = self * n }\nworkflow main() -> Text { return \"x\" }\n");
    assert!(got.contains("the language's own"), "{got}");
}

/// A record of the program that has an amount and a currency is written into
/// a text as any record is.
#[test]
fn a_record_with_an_amount_and_a_currency_is_not_an_amount() {
    let src = "type Price { amount: Int  currency: Text }\nworkflow main() -> Text { return \"{Price { amount: 1850, currency: \"EUR\" }}\" }\ntest \"t\" { run main()  expect done  expect result == \"\\{\\\"amount\\\":1850,\\\"currency\\\":\\\"EUR\\\"\\}\" }\n";
    assert_eq!(failed(src), Vec::<String>::new());
}

#[test]
fn two_currencies_stop_the_run() {
    for e in [
        "money(500, \"EUR\") + 3 USD",
        "5 EUR - money(300, \"USD\")",
        "money(500, \"EUR\") > 3 USD",
        "(5 EUR).max(3 USD)",
        "[5 EUR, 3 USD].sum ?? 0 EUR",
        "[5 EUR, 3 USD].sort.len",
    ] {
        let got = worth(e);
        assert!(got.contains("in two currencies"), "{e}: {got}");
    }
}

#[test]
fn what_an_amount_is_not_is_said_before_the_run() {
    for (e, says) in [
        ("5 EUR + 3", "`+` of a Money and an Int"),
        ("5 EUR + 3 USD", "in two currencies"),
        ("5 EUR <= 3 USD", "in two currencies"),
        ("5 EUR > 3", "`>` of a Money and an Int"),
        ("5 EUR / 2", ".shares(3)"),
        ("5 EUR * 5 EUR", "multiplied by a whole number"),
        ("18.505 EUR", "more decimals"),
        ("1.5 JPY", "more decimals"),
        ("1.5", "write its currency"),
        ("(5 EUR).cents", "cents"),
        ("[5 EUR].sum + 1 EUR", "may be none"),
    ] {
        let got = said(&format!(
            "workflow main() -> Text {{\n  let x = {e}\n  return \"{{x}}\"\n}}\n"
        ));
        assert!(got.contains(says), "{e}: {got}");
    }
}

const SHOP: &str = r#"
use roles { owner, finance }

api bank {
  url: "https://bank.example"
  tool pay(order: Text, amount: Money) -> Text once by order post "/payments" "Pays an order."
}

policy {
  rule payments for bank.pay {
    auto when amount <= 500 EUR
    ask finance otherwise
  }
  LIMIT
}

workflow buy(order: Text, amount: Money) -> Text {
  access { run: [owner] }
  call pay(order: order, amount: amount) -> receipt: Text
  return receipt
}

workflow two(first: Money, second: Money) -> Text {
  access { run: [owner] }
  call pay(order: "a", amount: first) -> one: Text
  call pay(order: "b", amount: second) -> other: Text
  return "{one} {other}"
}
"#;

/// Why the one run of `run` fails, with a bank that says "ok".
fn refused(limit: &str, run: &str) -> String {
    let test =
        format!("test \"t\" {{ tool pay returns \"ok\"  run {run} as owner  expect done }}\n");
    let p = Program::parse(&shop(limit, &test)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    p.test().remove(0).failures.join("; ")
}

fn shop(limit: &str, tests: &str) -> String {
    SHOP.replace("LIMIT", limit) + tests
}

#[test]
fn a_total_is_kept_in_its_currency() {
    let limit = "limit total bank.pay.amount to 800.00 EUR";
    assert_eq!(refused(limit, "two(first: 400 EUR, second: 400 EUR)"), "");
    let why = refused(limit, "two(first: 400 EUR, second: 400.01 EUR)");
    assert!(
        why.contains("800.00 EUR in all")
            && why.contains("400.00 EUR is spent")
            && why.contains("asks 400.01 EUR"),
        "{why}"
    );
}

/// A limit in one currency is not a way out through another, nor through an
/// amount below zero.
#[test]
fn a_payment_no_limit_speaks_for_is_not_made() {
    for limit in [
        "limit total bank.pay.amount to 800.00 EUR",
        "limit total bank.pay.amount to 800.00 EUR per day",
        "limit total bank.pay.amount to 800.00 EUR per run per order(order)",
    ] {
        assert_eq!(
            refused(limit, "buy(order: \"a\", amount: 1 EUR)"),
            "",
            "{limit}"
        );
        let why = refused(limit, "two(first: -500 EUR, second: 500 EUR)");
        assert!(why.contains("below zero"), "{limit}: {why}");
        let why = refused(limit, "buy(order: \"a\", amount: 1 USD)");
        assert!(why.contains("none in USD"), "{limit}: {why}");
    }
    let both = "limit total bank.pay.amount to 800.00 EUR per day\n  limit total bank.pay.amount to 90000 JPY per day";
    assert_eq!(refused(both, "buy(order: \"a\", amount: 300 EUR)"), "");
    let why = refused(both, "buy(order: \"a\", amount: 1 USD)");
    assert!(why.contains("in EUR, JPY and none in USD"), "{why}");
}

/// `auto when amount <= 500 EUR`, asked of dollars, holds of nothing: the
/// payment is not let through alone.
#[test]
fn a_rule_in_one_currency_lets_no_other_through() {
    let tests = r#"
test "small" { tool pay returns "ok"  run buy(order: "a", amount: 500 EUR) as owner  expect done }
test "large waits" { tool pay returns "ok"  run buy(order: "a", amount: 500.01 EUR) as owner  expect waiting }
"#;
    assert_eq!(failed(&shop("", tests)), Vec::<String>::new());
    let why = refused("", "buy(order: \"a\", amount: 1 USD)");
    assert!(!why.is_empty(), "a dollar went through a rule in euros");
    assert!(why.contains("waiting"), "{why}");
}

/// A rule that cannot be worked out is held to its strictest arm: `auto
/// otherwise` is no way round `never when amount > 1000 EUR`.
#[test]
fn an_amount_a_rule_cannot_compare_is_never_let_through() {
    let src = SHOP
        .replace(
            "auto when amount <= 500 EUR",
            "never when amount > 1000 EUR",
        )
        .replace("ask finance otherwise", "auto otherwise")
        .replace("LIMIT", "");
    let play = |amount: &str| {
        let test = format!("test \"t\" {{ tool pay returns \"ok\"  run buy(order: \"a\", amount: {amount}) as owner  expect done }}\n");
        let p =
            Program::parse(&(src.clone() + &test)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        p.test().remove(0).failures.join("; ")
    };
    assert_eq!(play("5 EUR"), "");
    let why = play("1000000 USD");
    assert!(why.contains("does not allow this call"), "{why}");
}

#[test]
fn a_limit_says_its_most_as_its_input_is() {
    for (limit, says) in [
        ("limit total bank.pay.amount to 800", "with its currency"),
        (
            "limit total bank.pay.order to 800 EUR",
            "only a whole number or an amount",
        ),
        ("limit total bank.pay.amount to 800 EUR per day", ""),
    ] {
        let got = said(&shop(limit, ""));
        if says.is_empty() {
            assert!(got.is_empty(), "{limit}: {got}");
        } else {
            assert!(got.contains(says), "{limit}: {got}");
        }
    }
}
