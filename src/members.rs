//! The `.to_*` and `.is_*` of the language, as Rust has them: what a value
//! turns into, and what can be asked of it, written after it.
//!
//! `"1 060,00 €".to_cents` is 106000, `"8 mars 2027".to_date` is
//! "2027-03-08", `106050.to_grouped(2)` is "1,060.50", `ref.is_digits` says
//! whether a text is only digits. Each may be written with `()` or without,
//! as fields are (`t.is_empty` or `t.is_empty()`). A program's method takes
//! none of these names.

use crate::ast::Type;
use crate::math;
use crate::money::Money;
use crate::number::Num;
use serde_json::Value;

/// What a member is asked of.
#[derive(Clone, Copy, PartialEq)]
enum On {
    Text,
    Int,
    Number,
    Money,
    Duration,
    List,
    Any,
}

#[derive(Clone, Copy)]
enum G {
    Bool,
    Int,
    Number,
    MaybeNumber,
    Text,
    Duration,
    MaybeDuration,
    MaybeInt,
    MaybeText,
    TextList,
    /// An item of the list, or none.
    MaybeItem,
    /// Each item with its place, from 1: `List<(Int, T)>`.
    Enumerated,
    /// The lists of a list, end to end.
    Flat,
    /// The list cut into lists of so many.
    Chunked,
    /// The value itself.
    Same,
    /// The value, so many times.
    Many,
}

#[derive(Clone, Copy)]
enum P {
    Int,
    Number,
    /// A rate: a number, or a text that writes one.
    Rate,
    Text,
    Duration,
    TextList,
    /// A list of the same type as the one it is asked of.
    Same,
}

struct M {
    name: &'static str,
    on: On,
    params: &'static [P],
    gives: G,
    says: &'static str,
}

/// Whether a method of this name is there, and none of them takes a value.
pub fn takes_nothing(name: &str) -> bool {
    let mut known = MEMBERS.iter().filter(|m| m.name == name).peekable();
    known.peek().is_some() && known.all(|m| m.params.is_empty())
}

const MEMBERS: &[M] = &[
    // Text: what can be asked of it.
    M { name: "is_empty", on: On::Text, params: &[], gives: G::Bool, says: "it has no character" },
    M { name: "is_blank", on: On::Text, params: &[], gives: G::Bool, says: "it has nothing but spaces and line breaks" },
    M { name: "is_digits", on: On::Text, params: &[], gives: G::Bool, says: "it is one or more digits and nothing else" },
    M { name: "is_int", on: On::Text, params: &[], gives: G::Bool, says: "it spells a whole number (`.to_int` reads it)" },
    M { name: "is_number", on: On::Text, params: &[], gives: G::Bool, says: "it holds a number, however written (\"1 060,00 €\", \"£1,340.00\")" },
    M { name: "is_date", on: On::Text, params: &[], gives: G::Bool, says: "it is a date written YYYY-MM-DD" },
    M { name: "is_email", on: On::Text, params: &[], gives: G::Bool, says: "it is an email address (one @, a dot after it, no space)" },
    M { name: "is_url", on: On::Text, params: &[], gives: G::Bool, says: "it is a web address (http:// or https://, no space)" },
    M { name: "is_decimal", on: On::Text, params: &[P::Int], gives: G::Bool, says: "it is digits, then perhaps a dot and at most so many decimals: \"18.50\".is_decimal(2)" },
    M { name: "is_iban", on: On::Text, params: &[], gives: G::Bool, says: "it is an IBAN, spaces aside: its country's length and its check digits (mod 97) hold" },
    M { name: "to_iban", on: On::Text, params: &[], gives: G::MaybeText, says: "the first IBAN it writes, checked, in capitals and without spaces: \"IBAN: gb82 west 1234 5698 7654 32\" is \"GB82WEST12345698765432\"; none if it writes none that holds" },
    M { name: "iban_country", on: On::Text, params: &[], gives: G::MaybeText, says: "the country of an IBAN, its first two letters (\"FR\"), or none when it is not one" },
    M { name: "iban_printed", on: On::Text, params: &[], gives: G::MaybeText, says: "an IBAN as it is printed, in groups of four: \"GB82 WEST 1234 5698 7654 32\", or none when it is not one" },
    M { name: "language", on: On::Text, params: &[], gives: G::Text, says: "the language it is written in, as a code (\"de\", \"en\", \"fr\"…), or \"und\" when it is too short or too mixed to tell: worked out from its script and its little words, the same on every machine" },
    M { name: "in_language", on: On::Text, params: &[P::Text], gives: G::Bool, says: "it is not written in another language than the code given: it is in it, or too short to tell (`.language` is \"und\")" },
    M { name: "contains_any", on: On::Text, params: &[P::TextList], gives: G::Bool, says: "it holds at least one of the texts of a list, letter for letter (`out.lower.contains_any([\"refund by\"])` for capitals aside)" },
    M { name: "is_upper", on: On::Text, params: &[], gives: G::Bool, says: "it has letters, all of them capitals" },
    M { name: "is_lower", on: On::Text, params: &[], gives: G::Bool, says: "it has letters, none of them capitals" },
    // Text: what it turns into.
    M { name: "to_int", on: On::Text, params: &[], gives: G::MaybeInt, says: "the whole number it spells, or none" },
    M { name: "to_number", on: On::Text, params: &[], gives: G::MaybeNumber, says: "the number it spells, with a point: \"0.87\", \"-3\", \"1e-4\"; none for anything else (`.to_scaled(2)` reads one written for people, \"1 060,50\")" },
    M { name: "to_cents", on: On::Text, params: &[], gives: G::MaybeInt, says: "the amount it writes, in hundredths, however written: \"1 060,00 €\" is 106000; none if it writes none, or more than two decimals" },
    M { name: "to_scaled", on: On::Text, params: &[P::Int], gives: G::MaybeInt, says: "the number it writes times ten to the places: \"1.5\".to_scaled(2) is 150" },
    M { name: "to_date", on: On::Text, params: &[], gives: G::MaybeText, says: "the first date it writes, however written (\"8 mars 2027\", \"20.3.2027\", \"03/30/2027\"), as YYYY-MM-DD, or none" },
    M { name: "currencies", on: On::Text, params: &[], gives: G::TextList, says: "the currencies it mentions, by their codes, in the order they first come: \"£1,340.00 (EUR 1,567.80)\" gives [\"GBP\", \"EUR\"]; € $ £ ¥ ₹ and the codes themselves are read" },
    M { name: "to_upper", on: On::Text, params: &[], gives: G::Text, says: "in capitals" },
    M { name: "to_lower", on: On::Text, params: &[], gives: G::Text, says: "in small letters" },
    M { name: "to_words", on: On::Text, params: &[], gives: G::TextList, says: "its words, cut at spaces and line breaks" },
    M { name: "to_chars", on: On::Text, params: &[], gives: G::TextList, says: "its characters, one by one" },
    M { name: "without", on: On::Text, params: &[P::Text], gives: G::Text, says: "without any of the characters given: \"1 060,00\".without(\" ,.\") is \"106000\"" },
    M { name: "digits", on: On::Text, params: &[], gives: G::Text, says: "its digits alone: \"1 060,00\" is \"106000\"" },
    M { name: "trim_start", on: On::Text, params: &[], gives: G::Text, says: "without the spaces in front" },
    M { name: "trim_end", on: On::Text, params: &[], gives: G::Text, says: "without the spaces behind" },
    M { name: "strip_prefix", on: On::Text, params: &[P::Text], gives: G::MaybeText, says: "what follows a beginning, or none when it does not begin so" },
    M { name: "strip_suffix", on: On::Text, params: &[P::Text], gives: G::MaybeText, says: "what comes before an ending, or none when it does not end so" },
    M { name: "find", on: On::Text, params: &[P::Text], gives: G::MaybeInt, says: "where a text first starts in it, counted from 1, or none" },
    M { name: "count_of", on: On::Text, params: &[P::Text], gives: G::Int, says: "how many times a text is in it, without overlaps" },
    M { name: "repeat", on: On::Text, params: &[P::Int], gives: G::Text, says: "it, so many times over" },
    M { name: "labelled", on: On::Text, params: &[P::Text], gives: G::MaybeText, says: "what follows a label and its `:` (or `=`) on the first line that has them: \"Received: 2027-03-09\" for \"Received\" is \"2027-03-09\"" },
    // Text: patterns (regular expressions, as Rust's `regex` reads them:
    // no look-around, no back-references, and every search takes a time in
    // proportion to the text, never more).
    M { name: "matches", on: On::Text, params: &[P::Text], gives: G::Bool, says: "a pattern is found in it: \"PO-3101\".matches(r\"^PO-\\d+$\") (a regular expression, best written as a raw text r\"...\"; `(?i)` in front for capitals aside)" },
    M { name: "find_all", on: On::Text, params: &[P::Text], gives: G::TextList, says: "every piece of it a pattern finds, in order: the whole piece, or its first group `( )` when the pattern has one" },
    M { name: "capture", on: On::Text, params: &[P::Text], gives: G::MaybeText, says: "what the first group `( )` of a pattern holds where it is first found (the whole piece when the pattern has no group), or none" },
    M { name: "captures", on: On::Text, params: &[P::Text], gives: G::TextList, says: "every group of a pattern where it is first found, in order (a group that took nothing is \"\"), or [] when it is not found" },
    M { name: "replace_all", on: On::Text, params: &[P::Text, P::Text], gives: G::Text, says: "every piece a pattern finds put in place by a text, where $1, $2 are its groups: \"2027-03-08\".replace_all(r\"(\\d+)-(\\d+)-(\\d+)\", \"$3/$2/$1\") is \"08/03/2027\"" },
    M { name: "split_by", on: On::Text, params: &[P::Text], gives: G::TextList, says: "cut wherever a pattern is found: \"a, b;c\".split_by(\"[,;] *\") is [\"a\", \"b\", \"c\"]" },
    // Text: pieces and widths, counted in characters.
    M { name: "slice", on: On::Text, params: &[P::Int, P::Int], gives: G::Text, says: "so many characters from a place, counted from 1: \"Leash\".slice(2, 3) is \"eas\" (what is past the end is left out)" },
    M { name: "first_chars", on: On::Text, params: &[P::Int], gives: G::Text, says: "its first so many characters (all of it when it is shorter)" },
    M { name: "last_chars", on: On::Text, params: &[P::Int], gives: G::Text, says: "its last so many characters (all of it when it is shorter)" },
    M { name: "pad_start", on: On::Text, params: &[P::Int, P::Text], gives: G::Text, says: "a character in front up to a width: \"7\".pad_start(3, \"0\") is \"007\"" },
    M { name: "pad_end", on: On::Text, params: &[P::Int, P::Text], gives: G::Text, says: "a character behind up to a width" },
    M { name: "shortened", on: On::Text, params: &[P::Int], gives: G::Text, says: "cut to at most so many characters, ending in … when it was cut" },
    M { name: "capitalized", on: On::Text, params: &[], gives: G::Text, says: "its first letter a capital" },
    M { name: "line_count", on: On::Text, params: &[], gives: G::Int, says: "how many lines it has (0 for no text)" },
    // Text: encodings.
    // Text: XML, a feed's or a service's.
    M { name: "elements", on: On::Text, params: &[P::Text], gives: G::TextList, says: "each element of a name in an XML text (RSS, Atom, a site map), written as it was, so that the same can be asked of it: feed.elements(\"item\")" },
    M { name: "element", on: On::Text, params: &[P::Text], gives: G::MaybeText, says: "the words of the first element of a name in an XML text, or none when there is none: item.element(\"title\")" },
    M { name: "attribute", on: On::Text, params: &[P::Text, P::Text], gives: G::MaybeText, says: "what an attribute says in the first element of a name that has it: entry.attribute(\"link\", \"href\"), or none" },
    M { name: "from_html", on: On::Text, params: &[], gives: G::Text, says: "the words of an HTML page, as `fetch_page` gives them: headings as `#`, lists, tables a row a line, a link as `text (address)`, no script or style" },
    M { name: "to_html", on: On::Text, params: &[], gives: G::Text, says: "written as HTML, from the Markdown it is in: headings, lists, tables, code, bold, links; HTML written in it is shown and never played, and a picture is a link to it" },
    M { name: "escape_html", on: On::Text, params: &[], gives: G::Text, says: "with `&`, `<`, `>` and quotes written so that a page shows them: for what goes into HTML the program writes" },
    M { name: "sha256", on: On::Text, params: &[], gives: G::Text, says: "its SHA-256, in hexadecimal (of its UTF-8 bytes)" },
    M { name: "sha384", on: On::Text, params: &[], gives: G::Text, says: "its SHA-384, in hexadecimal" },
    M { name: "sha512", on: On::Text, params: &[], gives: G::Text, says: "its SHA-512, in hexadecimal" },
    M { name: "sha1", on: On::Text, params: &[], gives: G::Text, says: "its SHA-1, in hexadecimal: for a service that asks for one, never to tell whether a text was changed (`.sha256`, `sign`)" },
    M { name: "md5", on: On::Text, params: &[], gives: G::Text, says: "its MD5, in hexadecimal: for a service that asks for one, never to tell whether a text was changed (`.sha256`, `sign`)" },
    M { name: "to_base64", on: On::Text, params: &[], gives: G::Text, says: "its UTF-8 bytes in base64 (the standard alphabet, padded)" },
    M { name: "from_base64", on: On::Text, params: &[], gives: G::MaybeText, says: "the text base64 holds, or none when it is not base64 of UTF-8 text" },
    M { name: "url_encoded", on: On::Text, params: &[], gives: G::Text, says: "written to go in a web address: every byte but letters, digits and - . _ ~ as %XX" },
    M { name: "url_decoded", on: On::Text, params: &[], gives: G::MaybeText, says: "the text %XX stands for, + as a space, or none when it is not one" },
    // Dates, written YYYY-MM-DD.
    M { name: "add_days", on: On::Text, params: &[P::Int], gives: G::Text, says: "the date so many days on (back, below zero)" },
    M { name: "days_until", on: On::Text, params: &[P::Text], gives: G::Int, says: "the days from it to another date, below zero when that one comes first" },
    M { name: "weekday", on: On::Text, params: &[], gives: G::Text, says: "the day of the week of the date: \"Monday\"" },
    M { name: "add_months", on: On::Text, params: &[P::Int], gives: G::Text, says: "the date so many months on (back, below zero), the day kept or the month's last: \"2027-01-31\".add_months(1) is \"2027-02-28\"" },
    M { name: "add_years", on: On::Text, params: &[P::Int], gives: G::Text, says: "the date so many years on, 29 February becoming the 28th" },
    M { name: "add_workdays", on: On::Text, params: &[P::Int], gives: G::Text, says: "the date so many working days on (Monday to Friday; back, below zero)" },
    M { name: "workdays_until", on: On::Text, params: &[P::Text], gives: G::Int, says: "the working days (Monday to Friday) after it, up to another date and that one included; below zero when that one comes first" },
    M { name: "is_weekend", on: On::Text, params: &[], gives: G::Bool, says: "the date is a Saturday or a Sunday" },
    M { name: "month_start", on: On::Text, params: &[], gives: G::Text, says: "the first day of the date's month" },
    M { name: "month_end", on: On::Text, params: &[], gives: G::Text, says: "the last day of the date's month" },
    M { name: "week_start", on: On::Text, params: &[], gives: G::Text, says: "the Monday of the date's week" },
    M { name: "year_of", on: On::Text, params: &[], gives: G::Int, says: "the date's year" },
    M { name: "month_of", on: On::Text, params: &[], gives: G::Int, says: "the date's month, 1 to 12" },
    M { name: "day_of", on: On::Text, params: &[], gives: G::Int, says: "the date's day of the month" },
    M { name: "iso_week", on: On::Text, params: &[], gives: G::Int, says: "the number of the date's week, as ISO 8601 counts them (1 to 53)" },
    M { name: "formatted", on: On::Text, params: &[P::Text], gives: G::Text, says: "the date written another way: YYYY, YY, MMMM (the month, in English), MMM, MM, M, DD, D, dddd (the day), ddd; \"2027-03-08\".formatted(\"D MMMM YYYY\") is \"8 March 2027\"" },
    // Moments, written as `started` is (2027-01-01T23:30:00Z).
    M { name: "is_moment", on: On::Text, params: &[], gives: G::Bool, says: "it is a moment written in RFC 3339, as `started` is" },
    M { name: "add_ms", on: On::Text, params: &[P::Int], gives: G::Text, says: "the moment so many milliseconds on (back, below zero), in UTC" },
    M { name: "add_seconds", on: On::Text, params: &[P::Int], gives: G::Text, says: "the moment so many seconds on (back, below zero), in UTC" },
    M { name: "add_minutes", on: On::Text, params: &[P::Int], gives: G::Text, says: "the moment so many minutes on (back, below zero), in UTC" },
    M { name: "add_hours", on: On::Text, params: &[P::Int], gives: G::Text, says: "the moment so many hours on (back, below zero), in UTC" },
    M { name: "minutes_until", on: On::Text, params: &[P::Text], gives: G::Int, says: "the whole minutes from it to another moment, below zero when that one comes first" },
    M { name: "ms_until", on: On::Text, params: &[P::Text], gives: G::Int, says: "the milliseconds from it to another moment, below zero when that one comes first" },
    M { name: "seconds_until", on: On::Text, params: &[P::Text], gives: G::Int, says: "the whole seconds from it to another moment, below zero when that one comes first" },
    M { name: "time_until", on: On::Text, params: &[P::Text], gives: G::Duration, says: "how long it is from it to another moment (or day), below zero when that one comes first: started.time_until(answered)" },
    M { name: "later_by", on: On::Text, params: &[P::Duration], gives: G::Text, says: "the moment so much later, in UTC (earlier, below zero): started.later_by(1h30m); of a day, by whole days" },
    M { name: "to_duration", on: On::Text, params: &[], gives: G::MaybeDuration, says: "the duration it writes (\"90s\", \"1h30m\", \"PT15M\"), or none" },
    M { name: "is_before", on: On::Text, params: &[P::Text], gives: G::Bool, says: "whether it comes before another day, or before another moment" },
    M { name: "day_in", on: On::Text, params: &[P::Text], gives: G::Text, says: "the date it is at that moment in a time zone (IANA: \"Europe/Paris\")" },
    M { name: "time_in", on: On::Text, params: &[P::Text], gives: G::Text, says: "the hour it is at that moment in a time zone, as HH:MM" },
    M { name: "next_at", on: On::Text, params: &[P::Text, P::Text], gives: G::Text, says: "the next moment after it at which the clocks of a time zone say that hour: started.next_at(\"02:00\", \"Europe/Paris\")" },
    M { name: "is_cron", on: On::Text, params: &[], gives: G::Bool, says: "it is a cron of five fields that some day fits: \"0 9 * * mon-fri\".is_cron" },
    M { name: "next_cron", on: On::Text, params: &[P::Text, P::Text], gives: G::Text, says: "the next moment after it that a cron lets through, on the clocks of a time zone: started.next_cron(\"0 */2 * * *\", \"Europe/Paris\")" },
    M { name: "moment_at", on: On::Text, params: &[P::Text, P::Text], gives: G::Text, says: "the moment that date's clocks say that hour in a time zone: \"2027-01-04\".moment_at(\"09:00\", \"Europe/Paris\")" },
    // Whole numbers.
    M { name: "abs", on: On::Int, params: &[], gives: G::Int, says: "without its sign" },
    M { name: "signum", on: On::Int, params: &[], gives: G::Int, says: "-1, 0 or 1" },
    M { name: "is_zero", on: On::Int, params: &[], gives: G::Bool, says: "it is 0" },
    M { name: "is_positive", on: On::Int, params: &[], gives: G::Bool, says: "it is above 0" },
    M { name: "is_negative", on: On::Int, params: &[], gives: G::Bool, says: "it is below 0" },
    M { name: "is_even", on: On::Int, params: &[], gives: G::Bool, says: "it divides by 2" },
    M { name: "is_odd", on: On::Int, params: &[], gives: G::Bool, says: "it does not divide by 2" },
    M { name: "pow", on: On::Int, params: &[P::Int], gives: G::Int, says: "multiplied by itself so many times" },
    M { name: "div_round", on: On::Int, params: &[P::Int], gives: G::Int, says: "divided, to the nearest, a half away from zero" },
    M { name: "min", on: On::Int, params: &[P::Int], gives: G::Int, says: "the smaller of it and another" },
    M { name: "max", on: On::Int, params: &[P::Int], gives: G::Int, says: "the larger of it and another" },
    M { name: "clamp", on: On::Int, params: &[P::Int, P::Int], gives: G::Int, says: "held between a least and a most" },
    M { name: "to_decimal", on: On::Int, params: &[P::Int], gives: G::Text, says: "written with so many decimals: 106050.to_decimal(2) is \"1060.50\"" },
    M { name: "to_grouped", on: On::Int, params: &[P::Int], gives: G::Text, says: "the same, a comma between thousands: \"1,060.50\"" },
    M { name: "to_money", on: On::Int, params: &[], gives: G::Text, says: "an amount in hundredths, written as one: 106050.to_money is \"1,060.50\"" },
    M { name: "padded", on: On::Int, params: &[P::Int], gives: G::Text, says: "with zeros in front up to a width: 7.padded(3) is \"007\"" },
    M { name: "to_number", on: On::Int, params: &[], gives: G::Number, says: "the same number as a Number, which is not cut to a whole one when it is divided: 7.to_number / 2 is 3.5" },
    // Numbers that need not be whole.
    M { name: "rounded", on: On::Number, params: &[P::Int], gives: G::Number, says: "to so many places after the point, a half away from zero: 0.875.rounded(2) is 0.88" },
    M { name: "round", on: On::Number, params: &[], gives: G::Int, says: "the nearest whole number, a half away from zero" },
    M { name: "floor", on: On::Number, params: &[], gives: G::Int, says: "the whole number at or below it: -0.5 is -1" },
    M { name: "ceil", on: On::Number, params: &[], gives: G::Int, says: "the whole number at or above it" },
    M { name: "fixed", on: On::Number, params: &[P::Int], gives: G::Text, says: "written with exactly so many places: 1060.5.fixed(2) is \"1060.50\"" },
    M { name: "grouped", on: On::Number, params: &[P::Int], gives: G::Text, says: "the same, a comma between thousands: \"1,060.50\"" },
    M { name: "percent", on: On::Number, params: &[P::Int], gives: G::Text, says: "a share written in hundredths, with so many places: 0.875.percent(1) is \"87.5%\"" },
    M { name: "abs", on: On::Number, params: &[], gives: G::Number, says: "without its sign" },
    M { name: "is_zero", on: On::Number, params: &[], gives: G::Bool, says: "it is 0" },
    M { name: "is_positive", on: On::Number, params: &[], gives: G::Bool, says: "it is above 0" },
    M { name: "is_negative", on: On::Number, params: &[], gives: G::Bool, says: "it is below 0" },
    M { name: "min", on: On::Number, params: &[P::Number], gives: G::Number, says: "the smaller of it and another" },
    M { name: "max", on: On::Number, params: &[P::Number], gives: G::Number, says: "the larger of it and another" },
    M { name: "clamp", on: On::Number, params: &[P::Number, P::Number], gives: G::Number, says: "held between a least and a most" },
    M { name: "pow", on: On::Number, params: &[P::Int], gives: G::Number, says: "multiplied by itself so many times: 1.05.pow(10)" },
    M { name: "sqrt", on: On::Number, params: &[], gives: G::MaybeNumber, says: "its square root, or none below zero" },
    // Amounts of money.
    M { name: "minor", on: On::Money, params: &[], gives: G::Int, says: "how many of its currency's smallest unit: 18.50 EUR is 1850, 1500 JPY is 1500" },
    M { name: "currency", on: On::Money, params: &[], gives: G::Text, says: "its currency's ISO 4217 code: \"EUR\"" },
    M { name: "amount", on: On::Money, params: &[], gives: G::Text, says: "the amount alone, with its currency's decimals: \"1060.50\"" },
    M { name: "grouped", on: On::Money, params: &[], gives: G::Text, says: "written with a comma between thousands: \"1,060.50 EUR\"" },
    M { name: "abs", on: On::Money, params: &[], gives: G::Same, says: "without its sign" },
    M { name: "is_zero", on: On::Money, params: &[], gives: G::Bool, says: "it is nothing" },
    M { name: "is_positive", on: On::Money, params: &[], gives: G::Bool, says: "it is above zero" },
    M { name: "is_negative", on: On::Money, params: &[], gives: G::Bool, says: "it is below zero" },
    M { name: "min", on: On::Money, params: &[P::Same], gives: G::Same, says: "the smaller of it and another amount in its currency" },
    M { name: "max", on: On::Money, params: &[P::Same], gives: G::Same, says: "the larger of it and another amount in its currency" },
    M { name: "times", on: On::Money, params: &[P::Rate], gives: G::Same, says: "at a rate, to the nearest (a half away from zero), as `*` does: (19.99 EUR).times(0.2) is 4.00 EUR; the rate may be a text that writes one, \"0.20\"" },
    M { name: "converted", on: On::Money, params: &[P::Rate, P::Text], gives: G::Same, says: "in another currency, at the rate one of its units is worth there: (1500 JPY).converted(0.0061, \"EUR\") is 9.15 EUR" },
    M { name: "shares", on: On::Money, params: &[P::Int], gives: G::Many, says: "so many shares that add up to it exactly: (10.00 EUR).shares(3) is 3.34, 3.33 and 3.33 EUR" },
    // Durations, held as the text that writes them.
    M { name: "in_ms", on: On::Duration, params: &[], gives: G::Int, says: "how many milliseconds it is: (1s).in_ms is 1000" },
    M { name: "in_seconds", on: On::Duration, params: &[], gives: G::Number, says: "how many seconds it is: (90s).in_seconds is 90" },
    M { name: "in_minutes", on: On::Duration, params: &[], gives: G::Number, says: "how many minutes it is, whole or not: (90s).in_minutes is 1.5" },
    M { name: "in_hours", on: On::Duration, params: &[], gives: G::Number, says: "how many hours it is, whole or not" },
    M { name: "in_days", on: On::Duration, params: &[], gives: G::Number, says: "how many days of 24 hours it is, whole or not" },
    M { name: "abs", on: On::Duration, params: &[], gives: G::Same, says: "without its sign" },
    M { name: "min", on: On::Duration, params: &[P::Same], gives: G::Same, says: "the shorter of it and another" },
    M { name: "max", on: On::Duration, params: &[P::Same], gives: G::Same, says: "the longer of it and another" },
    M { name: "to_iso", on: On::Duration, params: &[], gives: G::Text, says: "as ISO 8601 writes it: (90s).to_iso is \"PT1M30S\"" },
    M { name: "in_units", on: On::Duration, params: &[], gives: G::Text, says: "written with the largest units first: (90m).in_units is \"1h30m\"" },
    // Lists.
    M { name: "is_empty", on: On::List, params: &[], gives: G::Bool, says: "it has no item" },
    M { name: "min", on: On::List, params: &[], gives: G::MaybeItem, says: "its smallest number, or none" },
    M { name: "max", on: On::List, params: &[], gives: G::MaybeItem, says: "its largest number, or none" },
    M { name: "enumerate", on: On::List, params: &[], gives: G::Enumerated, says: "each item with its place, from 1: `for (i, f) in files.enumerate { ... }`" },
    M { name: "flatten", on: On::List, params: &[], gives: G::Flat, says: "the lists of a list, end to end" },
    M { name: "chunks", on: On::List, params: &[P::Int], gives: G::Chunked, says: "the list cut into lists of so many (the last may hold fewer)" },
    M { name: "chunks_by_bytes", on: On::List, params: &[P::Int], gives: G::Chunked, says: "the list cut into lists whose JSON is no larger than so many bytes; an item that is larger by itself stands alone in its list" },
    M { name: "windows", on: On::List, params: &[P::Int], gives: G::Chunked, says: "every run of so many items side by side, in order: [1, 2, 3].windows(2) is [[1, 2], [2, 3]] (none when the list is shorter)" },
    M { name: "slice", on: On::List, params: &[P::Int, P::Int], gives: G::Same, says: "so many items from a place, counted from 1 (what is past the end is left out)" },
    M { name: "take_last", on: On::List, params: &[P::Int], gives: G::Same, says: "the last so many items, in order; all of them when there are fewer: turns.take_last(20)" },
    M { name: "intersect", on: On::List, params: &[P::Same], gives: G::Same, says: "the items that are also in another list, once each, in this list's order" },
    M { name: "minus", on: On::List, params: &[P::Same], gives: G::Same, says: "the items that are not in another list, in order" },
    M { name: "union", on: On::List, params: &[P::Same], gives: G::Same, says: "the items of both lists, once each: this list's first, then the other's that are new" },
    M { name: "average", on: On::List, params: &[], gives: G::MaybeItem, says: "the mean of a list of numbers, or none on an empty list; of whole numbers (Int), to the nearest, a half away from zero" },
    // Anything.
    M { name: "to_text", on: On::Any, params: &[], gives: G::Text, says: "written as text, as `\"{x}\"` writes it" },
    M { name: "vouch", on: On::Any, params: &[P::Text], gives: G::Same, says: "itself, with the reason in words that the program holds it safe wherever untrusted text may not go: `reply.vouch(\"it holds only figures its sources give\")`" },
    M { name: "to_json", on: On::Any, params: &[], gives: G::Text, says: "written as JSON: a record as an object, a list as an array, a text quoted and escaped" },
    M { name: "to_xml", on: On::Any, params: &[P::Text], gives: G::Text, says: "written as XML, one element of the name it is given: a field is an element inside it, a list its element once for each item, a key \"@id\" an attribute: `order.to_xml(\"order\")`" },
];

fn on_of(t: &Type) -> On {
    match t {
        Type::Text
        | Type::Url
        | Type::Audio
        | Type::Image
        | Type::Video
        | Type::Document
        | Type::Model3D
        | Type::File => On::Text,
        Type::Int => On::Int,
        Type::Number => On::Number,
        Type::Money => On::Money,
        Type::Duration => On::Duration,
        Type::List(_) => On::List,
        _ => On::Any,
    }
}

fn find(name: &str, on: On) -> Option<&'static M> {
    MEMBERS
        .iter()
        .find(|m| m.name == name && m.on == on)
        .or_else(|| MEMBERS.iter().find(|m| m.name == name && m.on == On::Any))
}

/// The language's own methods that take no value and were first written
/// as fields: each may be written with `()` or without, as the members
/// are (`s.len` or `s.len()`).
pub const FIELDS: [&str; 20] = [
    "len",
    "words",
    "numbers",
    "lower",
    "upper",
    "trim",
    "lines",
    "paragraphs",
    "sentences",
    "headings",
    "int",
    "reverse",
    "unique",
    "sort",
    "first",
    "last",
    "sum",
    "host",
    "exists",
    "is",
];

/// Whether it writes what it is asked of, whole, into a text.
pub fn writes(name: &str) -> bool {
    matches!(name, "to_text" | "to_json" | "to_xml" | "join" | "to_csv")
}

/// Whether any value has a member of this name: for the checker, which
/// knows the name before it knows the type.
pub fn known(name: &str) -> bool {
    MEMBERS.iter().any(|m| m.name == name)
}

/// Whether no method of a program may have this name. What only an amount of
/// money or a `Number` is asked (`.amount`, `.times`, `.rounded`) is left to
/// programs: they had those names first, on types of their own.
pub fn reserved(name: &str) -> bool {
    MEMBERS
        .iter()
        .any(|m| m.name == name && !matches!(m.on, On::Money | On::Number | On::Duration))
}

/// Whether an amount of money, or a `Number`, is asked this.
pub fn of_money(name: &str) -> bool {
    MEMBERS
        .iter()
        .any(|m| m.name == name && matches!(m.on, On::Money | On::Number))
}

/// Whether a duration is asked this.
pub fn of_time(name: &str) -> bool {
    MEMBERS
        .iter()
        .any(|m| m.name == name && m.on == On::Duration)
}

/// Whether the first value it is given is a rate, which a text may write.
pub fn a_rate(name: &str) -> bool {
    MEMBERS
        .iter()
        .any(|m| m.name == name && matches!(m.params.first(), Some(P::Rate)))
}

/// A member of a list as it is written once the types have said that the
/// list is of `Number`s: `[1, 2]` holds whole numbers, and its mean is 1.5.
pub(crate) fn of_numbers(name: &str) -> &'static str {
    match name {
        "average" => "number:average",
        _ => unreachable!("`{name}` is the same of any number"),
    }
}

/// Every name a value can be asked.
pub fn all_names() -> impl Iterator<Item = &'static str> {
    const OWN: [&str; 15] = [
        "all",
        "any",
        "at",
        "contains",
        "count",
        "starts_with",
        "ends_with",
        "filter",
        "map",
        "join",
        "or",
        "replace",
        "skip",
        "split",
        "take",
    ];
    MEMBERS.iter().map(|m| m.name).chain(OWN)
}

/// What a text, a list or a number is asked by this name, or by the name
/// another language has for it: `length(x)` is `x.len` here.
pub(crate) fn named(name: &str) -> Option<&'static str> {
    let lists = Type::List(Box::new(Type::Text));
    let have = || {
        all_names()
            .chain(plain_names(&lists).iter().copied())
            .chain(plain_names(&Type::Text).iter().copied())
    };
    let key = bare(name);
    have().find(|n| *n == name).or_else(|| {
        let (_, real) = ALIASES.iter().find(|(a, _)| *a == key)?;
        have().find(|n| n == real)
    })
}

/// The methods taking `x => ...` and those of a `Map`, which the checker
/// knows apart from the table: offered by `leash repl` after a `.`.
pub const LAMBDA_AND_MAP: [&str; 23] = [
    "find",
    "position",
    "sum_by",
    "max_by",
    "min_by",
    "sort_by",
    "flat_map",
    "filter_map",
    "group_by",
    "take_while",
    "skip_while",
    "unique_by",
    "partition",
    "keys",
    "values",
    "entries",
    "get",
    "has_key",
    "with",
    "without",
    "merge",
    "map_values",
    "to_map",
];

/// Every name `leash repl` offers after a `.`, once each and sorted.
pub fn offered_names() -> Vec<&'static str> {
    let mut all: Vec<&str> = all_names()
        .chain(FIELDS)
        .chain(LAMBDA_AND_MAP)
        .chain(crate::dates::NAMES.iter().copied())
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// What another language calls what a value has here, written without capitals
/// or `_`: the name alone is changed. Of two for one name, the first that the
/// type has.
const ALIASES: [(&str, &str); 64] = [
    ("length", "len"),
    ("lenght", "len"),
    ("size", "len"),
    ("count", "len"),
    ("uppercase", "upper"),
    ("toupper", "upper"),
    ("touppercase", "upper"),
    ("upcase", "upper"),
    ("lowercase", "lower"),
    ("tolower", "lower"),
    ("tolowercase", "lower"),
    ("downcase", "lower"),
    ("title", "capitalized"),
    ("titlecase", "capitalized"),
    ("strip", "trim"),
    ("lstrip", "trim_start"),
    ("rstrip", "trim_end"),
    ("includes", "contains"),
    ("startswith", "starts_with"),
    ("endswith", "ends_with"),
    ("substring", "slice"),
    ("substr", "slice"),
    ("truncate", "shortened"),
    ("padleft", "pad_start"),
    ("lpad", "pad_start"),
    ("zfill", "pad_start"),
    ("padright", "pad_end"),
    ("rpad", "pad_end"),
    ("ismatch", "matches"),
    ("test", "matches"),
    ("regex", "matches"),
    ("findall", "find_all"),
    ("scan", "find_all"),
    ("isnone", "exists"),
    ("isnotempty", "exists"),
    ("isnull", "exists"),
    ("empty", "is_empty"),
    ("tostr", "to_text"),
    ("tostring", "to_text"),
    ("tofloat", "to_number"),
    ("parsefloat", "to_number"),
    ("parseint", "to_int"),
    ("tofixed", "fixed"),
    ("plusdays", "add_days"),
    ("adddays", "add_days"),
    ("daysbetween", "days_until"),
    ("dayofweek", "weekday"),
    ("year", "year_of"),
    ("month", "month_of"),
    ("day", "day_of"),
    ("distinct", "unique"),
    ("uniq", "unique"),
    ("dedup", "unique"),
    ("head", "first"),
    ("some", "any"),
    ("every", "all"),
    ("group", "group_by"),
    ("where", "filter"),
    ("keyby", "to_map"),
    ("indexby", "to_map"),
    ("limit", "take"),
    ("tailn", "take_last"),
    ("lastn", "take_last"),
    ("drop", "skip"),
];

/// The same, where it is more than a name that changes: what is written here,
/// for a name without capitals or `_`. `tests/habits.rs` holds each form to
/// the compiler.
fn elsewhere(name: &str) -> Option<&'static str> {
    Some(match name {
        "push" | "append" | "add" | "concat" => {
            "a list with one more item is `xs + [x]`, and two texts are put together with `+`"
        }
        "remove" | "delete" => {
            "a list without an item is `xs.filter(x => x != y)`, a map without a key `m.without(\"key\")`"
        }
        "set" | "put" | "insert" | "update" => {
            "a value does not change: a map with one more key, or another value under it, is `m.with(\"key\", v)`"
        }
        "getor" | "getordefault" | "fetch" => {
            "what stands in for a key that is not there comes after `??`: `m.get(\"key\") ?? 0`"
        }
        "indexof" => {
            "in a text it is `t.find(\"a\")`, in a list `xs.position(x => x == y)`: each gives its place, from 1, or none"
        }
        "tail" | "rest" => "all but the first is `xs.skip(1)`",
        "charat" | "chars" => "its characters are `t.to_chars`, and one of them `t.slice(2, 1)`, counted from 1",
        "foreach" | "each" => "what is done for each item is a step, `for x in xs { ... }`",
        "reduce" | "fold" | "inject" | "aggregate" => {
            "what a list comes to is `xs.sum_by(x => x.cents)`, `xs.max_by(x => x.cents)`, `xs.count(x => x.cents > 0)` or `xs.map(x => x.name).join(\", \")`, or else an `fn` that calls itself on `xs.skip(1)`"
        }
        "orderby" | "sorted" | "sortwith" => {
            "in order it is `xs.sort`, or `xs.sort_by(x => x.name)`; `.reverse` after it for the other way"
        }
        "format" | "strftime" => {
            "a date is written another way with `day.formatted(\"DD/MM/YYYY\")`, a number with `.fixed(2)` or `.grouped(2)`"
        }
        "isbefore" | "before" | "isafter" | "after" => {
            "of two days or two moments, `a.is_before(b)` says that `b` is later"
        }
        "diff" => {
            "how far apart two moments are is `a.seconds_until(b)` or `a.minutes_until(b)`, two days `a.days_until(b)`"
        }
        "parsejson" | "json" | "fromjson" => {
            "what a JSON text holds is read by its path, `json_at(text, \"a.b\")`"
        }
        "sqrt" => "a root is asked of a `Number`: `n.to_number.sqrt`",
        "random" | "shuffle" | "sample" => {
            "one drawn of a list is `let x = random(xs)`, a step of its own: what was drawn is kept on the run's record, so that a run played again comes to the same"
        }
        _ => return None,
    })
}

/// The names a field or a method may have on a value of this type,
/// besides the members: what the type checker reads by name.
fn plain_names(t: &Type) -> &'static [&'static str] {
    match on_of(t) {
        On::List => &[
            "len", "exists", "reverse", "unique", "sort", "first", "last", "sum",
        ],
        On::Text => &[
            "len",
            "exists",
            "words",
            "lines",
            "lower",
            "upper",
            "trim",
            "numbers",
            "paragraphs",
            "sentences",
            "headings",
            "int",
            "host",
        ],
        _ => &["exists"],
    }
}

/// A name without its capitals and its `_`, which each language places in its
/// own way.
fn bare(name: &str) -> String {
    name.chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// " (did you mean `len`?)" for a member that is not there: the nearest of
/// those the type has (or a name another language uses for one), or of all
/// of them when the type is not known yet.
pub fn hint(t: Option<&Type>, name: &str) -> String {
    let mut have: Vec<&str> = match t {
        Some(t) => of_type(t).iter().map(|m| m.0).collect(),
        None => named(name).into_iter().chain(all_names()).collect(),
    };
    if let Some(t) = t {
        have.extend(plain_names(t));
    }
    have.extend(all_names().skip(MEMBERS.len()));
    if !t.is_some_and(|t| on_of(t) != On::List) {
        have.extend(crate::each::METHODS);
    }
    let lower = name.to_lowercase();
    if let (Some(Type::Named(record)), "with") = (t, name) {
        return format!(" (a record like another, with one field changed, is written `{record} {{ ...it, field: value }}`)");
    }
    let key = bare(name);
    // `groupBy` is `group_by` with another habit of writing.
    if let Some(real) = have.iter().find(|n| **n != name && bare(n) == key) {
        return format!(" (did you mean `{real}`?)");
    }
    if let Some(form) = elsewhere(&key) {
        return format!(" ({form})");
    }
    // What a map has, asked of a list: of its pairs, as `.group_by` gives.
    if let (Some(Type::List(item)), true) = (t, crate::maps::has_method(&lower)) {
        return match &**item {
            Type::Tuple(parts) if parts.len() == 2 => {
                format!(" (a map has it: `.to_map` makes one of these pairs, `xs.to_map.{lower}`)")
            }
            _ => {
                " (a map has it: `xs.to_map(x => key)` makes one, each item under the key it gives)"
                    .to_string()
            }
        };
    }
    let mut real = ALIASES.iter().filter(|(a, _)| *a == key).map(|(_, r)| r);
    if let Some(real) = real.find(|r| have.contains(r)) {
        return format!(" (did you mean `{real}`?)");
    }
    crate::check::near(name, have.into_iter())
}

/// The members a value of a type has, with what each gives and says: for
/// completion.
pub fn of_type(t: &Type) -> Vec<(&'static str, String, &'static str, bool)> {
    let on = on_of(t);
    MEMBERS
        .iter()
        .filter(|m| m.on == on || m.on == On::Any)
        .map(|m| {
            (
                m.name,
                crate::expr::type_name(&gives(m, t)),
                m.says,
                !m.params.is_empty(),
            )
        })
        .collect()
}

fn gives(m: &M, recv: &Type) -> Type {
    match m.gives {
        G::Bool => Type::Bool,
        G::Int => Type::Int,
        G::Number => Type::Number,
        G::MaybeNumber => Type::Optional(Box::new(Type::Number)),
        G::Text => Type::Text,
        G::Duration => Type::Duration,
        G::MaybeDuration => Type::Optional(Box::new(Type::Duration)),
        G::MaybeInt => Type::Optional(Box::new(Type::Int)),
        G::MaybeText => Type::Optional(Box::new(Type::Text)),
        G::TextList => Type::List(Box::new(Type::Text)),
        G::MaybeItem => match recv {
            Type::List(inner) => Type::Optional(inner.clone()),
            _ => Type::Optional(Box::new(Type::Int)),
        },
        G::Enumerated => match recv {
            Type::List(inner) => {
                Type::List(Box::new(Type::Tuple(vec![Type::Int, (**inner).clone()])))
            }
            _ => Type::hole(),
        },
        G::Flat => match recv {
            Type::List(inner) => match &**inner {
                Type::List(_) => (**inner).clone(),
                _ => Type::hole(),
            },
            _ => Type::hole(),
        },
        G::Chunked | G::Many => Type::List(Box::new(recv.clone())),
        G::Same => recv.clone(),
    }
}

/// What a member asked of a value of type `recv` takes and gives, if it
/// has one of that name: `Err` says how many values it takes when it is
/// given another number.
pub fn typed(name: &str, recv: &Type, given: usize) -> Option<Result<(Vec<Type>, Type), String>> {
    let m = find(name, on_of(recv))?;
    if m.on == On::List && matches!(name, "min" | "max" | "average") {
        if let Type::List(inner) = recv {
            if !matches!(**inner, Type::Int | Type::Number)
                && !(**inner == Type::Money && name != "average")
            {
                return Some(Err(format!("`.{name}` is asked of a list of numbers")));
            }
        }
    }
    if let (true, Type::List(inner)) = (name == "flatten", recv) {
        if !matches!(**inner, Type::List(_)) {
            return Some(Err("`.flatten` is asked of a list of lists".into()));
        }
    }
    if name == "to_xml" && matches!(recv, Type::List(_) | Type::Tuple(_)) {
        return Some(Err(format!(
            "`.to_xml`: {}",
            crate::xml::values::one_element("name")
        )));
    }
    if given != m.params.len() {
        return Some(Err(format!(
            "`.{name}` takes {} value(s), got {given}",
            m.params.len()
        )));
    }
    let params = m
        .params
        .iter()
        .map(|p| match p {
            P::Int => Type::Int,
            P::Number => Type::Number,
            // The types take a text there too (`a_rate`).
            P::Rate => Type::Number,
            P::Text => Type::Text,
            P::Duration => Type::Duration,
            P::TextList => Type::List(Box::new(Type::Text)),
            P::Same => recv.clone(),
        })
        .collect();
    Some(Ok((params, gives(m, recv))))
}

/// A member of a value, given its values: None if the value has none of
/// that name.
pub fn call(name: &str, recv: &Value, args: &[Value]) -> Option<Result<Value, String>> {
    if let ("number:average", Value::Array(items)) = (name, recv) {
        return Some(
            items
                .iter()
                .map(Num::read)
                .collect::<Result<Vec<_>, _>>()
                .and_then(|ns| crate::number::average(&ns))
                .map(|n| n.map_or(Value::Null, |n| n.value())),
        );
    }
    let on = match recv {
        // A duration is held as a text: what it is asked, no text is.
        Value::String(_) if of_time(name) => On::Duration,
        Value::String(_) => On::Text,
        // 3 may be an `Int` or a `Number`: what both are asked is the same,
        // and a value that is not whole says which it is.
        Value::Number(n) => {
            let whole = n.is_i64() || n.is_u64();
            let given = args.iter().any(Value::is_f64);
            if whole && !given && MEMBERS.iter().any(|m| m.name == name && m.on == On::Int) {
                On::Int
            } else {
                On::Number
            }
        }
        Value::Array(_) => On::List,
        Value::Object(m) if m.len() == 2 && m.contains_key("money") => match Money::read(recv) {
            Ok(_) => On::Money,
            Err(_) => On::Any,
        },
        _ => On::Any,
    };
    let m = find(name, on)?;
    if args.len() != m.params.len() {
        return Some(Err(format!(
            "`.{name}` takes {} value(s), got {}",
            m.params.len(),
            args.len()
        )));
    }
    Some(run(m, recv, args))
}

fn run(m: &M, recv: &Value, args: &[Value]) -> Result<Value, String> {
    let name = m.name;
    let int_arg = |i: usize| {
        args[i]
            .as_i64()
            .ok_or_else(|| format!("`.{name}` takes a whole number, not {}", args[i]))
    };
    let text_arg = |i: usize| {
        args[i]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("`.{name}` takes a text, not {}", args[i]))
    };
    let some = |v: Option<Value>| v.unwrap_or(Value::Null);
    let lib = |f: &str, a: Vec<Value>| math::call(f, &a);
    if m.on == On::Any {
        if name == "vouch" {
            return Ok(recv.clone());
        }
        return Ok(Value::String(match name {
            "to_json" => serde_json::to_string_pretty(recv).unwrap_or_default(),
            "to_xml" => crate::xml::values::written(&text_arg(0)?, recv)
                .map_err(|e| format!("`.to_xml`: {e}"))?,
            _ => crate::expr::text(recv),
        }));
    }
    if m.on == On::Duration {
        let ms = crate::span::ms(recv)?;
        return Ok(match name {
            "in_ms" => Value::from(ms),
            "to_iso" => Value::from(crate::span::as_iso(ms)),
            "in_units" => Value::from(crate::span::shown(ms)),
            "abs" => Value::from(crate::span::shown(ms.saturating_abs())),
            "min" | "max" => {
                let other = crate::span::ms(&args[0])?;
                match (name == "min") == (other < ms) {
                    true => args[0].clone(),
                    false => recv.clone(),
                }
            }
            _ => {
                let unit = match name {
                    "in_seconds" => "s",
                    "in_minutes" => "m",
                    "in_hours" => "h",
                    _ => "d",
                };
                crate::span::counted(ms, unit)?
            }
        });
    }
    if m.on == On::Money {
        let it = Money::read(recv)?;
        let other = || Money::read(&args[0]);
        let at = |currency: &str| match &args[0] {
            Value::Number(_) => it.at(&Num::read(&args[0])?, currency),
            _ => it.converted(&text_arg(0)?, currency),
        };
        return Ok(match name {
            "minor" => Value::from(it.minor),
            "currency" => Value::from(it.currency),
            "amount" => Value::from(it.amount()),
            "grouped" => Value::from(it.grouped()),
            "is_zero" => Value::Bool(it.minor == 0),
            "is_positive" => Value::Bool(it.minor > 0),
            "is_negative" => Value::Bool(it.minor < 0),
            "abs" => it.by(if it.minor < 0 { -1 } else { 1 })?.value(),
            "min" | "max" => {
                let o = other()?;
                let less = it.order(&o)? == std::cmp::Ordering::Less;
                if less == (name == "min") { it } else { o }.value()
            }
            "times" => at(&it.currency)?.value(),
            "converted" => at(&text_arg(1)?)?.value(),
            "shares" => Value::Array(it.shares(int_arg(0)?)?.iter().map(Money::value).collect()),
            _ => return Err(format!("an amount of money has no `.{name}`")),
        });
    }
    if m.on == On::Number {
        let it = Num::read(recv)?;
        let other = |i: usize| Num::read(&args[i]);
        let whole =
            |n: Num| (n.int()).ok_or_else(|| format!("`.{name}`: {n} is too large for an Int"));
        return Ok(match name {
            "rounded" => it.rounded(int_arg(0)?)?.value(),
            "round" => Value::from(whole(it.rounded(0)?)?),
            "floor" => Value::from(whole(it.down())?),
            "ceil" => Value::from(whole(it.up())?),
            "fixed" => Value::from(it.fixed(int_arg(0)?, false)?),
            "grouped" => Value::from(it.fixed(int_arg(0)?, true)?),
            "percent" => {
                let hundred = Num::read(&Value::from(100))?;
                Value::from(format!(
                    "{}%",
                    it.times(&hundred)?.fixed(int_arg(0)?, false)?
                ))
            }
            "abs" if it.sign() < 0 => it.negated().value(),
            "abs" => it.value(),
            "is_zero" => Value::Bool(it.sign() == 0),
            "is_positive" => Value::Bool(it.sign() > 0),
            "is_negative" => Value::Bool(it.sign() < 0),
            "min" | "max" => {
                let o = other(0)?;
                if it.order(&o).is_lt() == (name == "min") {
                    it
                } else {
                    o
                }
                .value()
            }
            "clamp" => {
                let (lo, hi) = (other(0)?, other(1)?);
                if lo.order(&hi).is_gt() {
                    return Err(format!("`.clamp({lo}, {hi})`: the least is above the most"));
                }
                if it.order(&lo).is_lt() {
                    lo
                } else if it.order(&hi).is_gt() {
                    hi
                } else {
                    it
                }
                .value()
            }
            "pow" => it.power(int_arg(0)?)?.value(),
            "sqrt" => some(it.root().map(|n| n.value())),
            _ => return Err(format!("a number has no `.{name}`")),
        });
    }
    if let Value::String(s) = recv {
        let t = s.as_str();
        let letters: Vec<char> = t.chars().filter(|c| c.is_alphabetic()).collect();
        return Ok(match name {
            "is_empty" => Value::Bool(t.is_empty()),
            "is_blank" => Value::Bool(t.trim().is_empty()),
            "is_digits" => Value::Bool(!t.is_empty() && t.chars().all(|c| c.is_ascii_digit())),
            "is_int" => Value::Bool(t.trim().parse::<i64>().is_ok()),
            "is_number" => Value::Bool(math::scaled(t, 12).is_some()),
            "is_date" => Value::Bool(math::day_number(t).is_some()),
            "is_email" => Value::Bool({
                let parts: Vec<&str> = t.split('@').collect();
                parts.len() == 2
                    && !parts[0].is_empty()
                    && parts[1].contains('.')
                    && !parts[1].starts_with('.')
                    && !parts[1].ends_with('.')
                    && !t.chars().any(char::is_whitespace)
            }),
            "is_url" => Value::Bool(
                (t.starts_with("http://") || t.starts_with("https://"))
                    && t.len() > 8
                    && !t.chars().any(char::is_whitespace),
            ),
            "is_decimal" => Value::Bool({
                let places = int_arg(0)?;
                match t.split_once('.') {
                    None => t.is_digits_only(),
                    Some((w, f)) => {
                        w.is_digits_only() && f.is_digits_only() && f.len() as i64 <= places
                    }
                }
            }),
            "without" => {
                let gone = text_arg(0)?;
                Value::String(t.chars().filter(|c| !gone.contains(*c)).collect())
            }
            "language" => Value::String(crate::language::detect(t).to_string()),
            "in_language" => Value::Bool(crate::language::in_language(t, &text_arg(0)?)),
            "contains_any" => Value::Bool(match &args[0] {
                Value::Array(list) => list
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|w| !w.is_empty() && t.contains(w)),
                other => {
                    return Err(format!(
                        "`.contains_any` takes a list of texts, not {other}"
                    ))
                }
            }),
            "is_iban" => Value::Bool(iban(t).is_some()),
            "to_iban" => some(iban_in(t).map(Value::String)),
            "iban_country" => some(iban(t).map(|i| Value::String(i[..2].to_string()))),
            "iban_printed" => some(iban(t).map(|i| {
                let groups: Vec<String> = i
                    .as_bytes()
                    .chunks(4)
                    .map(|c| String::from_utf8_lossy(c).into_owned())
                    .collect();
                Value::String(groups.join(" "))
            })),
            "is_upper" => {
                Value::Bool(!letters.is_empty() && letters.iter().all(|c| !c.is_lowercase()))
            }
            "is_lower" => {
                Value::Bool(!letters.is_empty() && letters.iter().all(|c| !c.is_uppercase()))
            }
            "to_int" => some(t.trim().parse::<i64>().ok().map(Value::from)),
            "to_number" => some(Num::parse(t).map(|n| n.value())),
            "to_cents" => some(math::scaled(t, 2).map(Value::from)),
            "to_scaled" => some(math::scaled(t, int_arg(0)?).map(Value::from)),
            "to_date" => some(math::date_in(t).map(Value::String)),
            "currencies" => Value::Array(
                currencies(t)
                    .into_iter()
                    .map(|c| Value::String(c.into()))
                    .collect(),
            ),
            "to_upper" => Value::String(t.to_uppercase()),
            "to_lower" => Value::String(t.to_lowercase()),
            "to_words" => Value::Array(
                t.split_whitespace()
                    .map(|w| Value::String(w.into()))
                    .collect(),
            ),
            "to_chars" => Value::Array(t.chars().map(|c| Value::String(c.to_string())).collect()),
            "digits" => Value::String(t.chars().filter(char::is_ascii_digit).collect()),
            "trim_start" => Value::String(t.trim_start().into()),
            "trim_end" => Value::String(t.trim_end().into()),
            "strip_prefix" => some(
                t.strip_prefix(text_arg(0)?.as_str())
                    .map(|r| Value::String(r.into())),
            ),
            "strip_suffix" => some(
                t.strip_suffix(text_arg(0)?.as_str())
                    .map(|r| Value::String(r.into())),
            ),
            "find" => {
                let needle = text_arg(0)?;
                some(
                    t.find(&needle)
                        .map(|at| Value::from(t[..at].chars().count() as i64 + 1)),
                )
            }
            "matches" => Value::Bool(pattern(&text_arg(0)?)?.is_match(t)),
            "find_all" => {
                let re = pattern(&text_arg(0)?)?;
                let group = re.captures_len() > 1;
                Value::Array(
                    re.captures_iter(t)
                        .filter_map(|c| c.get(if group { 1 } else { 0 }))
                        .map(|m| Value::String(m.as_str().into()))
                        .collect(),
                )
            }
            "capture" => {
                let re = pattern(&text_arg(0)?)?;
                let group = if re.captures_len() > 1 { 1 } else { 0 };
                some(
                    re.captures(t)
                        .and_then(|c| c.get(group))
                        .map(|m| Value::String(m.as_str().into())),
                )
            }
            "captures" => {
                let re = pattern(&text_arg(0)?)?;
                Value::Array(match re.captures(t) {
                    Some(c) => (1..c.len())
                        .map(|i| Value::String(c.get(i).map(|m| m.as_str()).unwrap_or("").into()))
                        .collect(),
                    None => vec![],
                })
            }
            "replace_all" => {
                let (found, by) = (pattern(&text_arg(0)?)?, text_arg(1)?);
                // A group said again may be all of the text.
                if by.len() > 1_000 || t.len() > 100_000 {
                    let n = found.find_iter(t).count().saturating_mul(by.len());
                    crate::shared::room_for(n.saturating_add(t.len()))?;
                }
                Value::String(found.replace_all(t, by.as_str()).into_owned())
            }
            "split_by" => Value::Array(
                pattern(&text_arg(0)?)?
                    .split(t)
                    .map(|p| Value::String(p.into()))
                    .collect(),
            ),
            "slice" => {
                let from = int_arg(0)?;
                let n = int_arg(1)?;
                if from < 1 {
                    return Err(format!("`.slice` counts from 1, not {from}"));
                }
                Value::String(
                    t.chars()
                        .skip(from as usize - 1)
                        .take(n.max(0) as usize)
                        .collect(),
                )
            }
            "from_html" => Value::String(crate::web::html_text(t.as_bytes(), "")),
            "elements" => Value::Array(
                crate::xml::elements(t, &text_arg(0)?)
                    .into_iter()
                    .map(Value::String)
                    .collect(),
            ),
            "element" => some(crate::xml::element(t, &text_arg(0)?).map(Value::String)),
            "attribute" => {
                some(crate::xml::attribute(t, &text_arg(0)?, &text_arg(1)?).map(Value::String))
            }
            "to_html" => Value::String(crate::markup::from_markdown(t)),
            "escape_html" => Value::String(crate::markup::escaped(t)),
            "first_chars" => Value::String(t.chars().take(int_arg(0)?.max(0) as usize).collect()),
            "last_chars" => {
                let n = int_arg(0)?.max(0) as usize;
                let len = t.chars().count();
                Value::String(t.chars().skip(len.saturating_sub(n)).collect())
            }
            "pad_start" | "pad_end" => {
                let width = int_arg(0)?.clamp(0, 100_000) as usize;
                let fill = text_arg(1)?;
                let mut fc = fill.chars();
                let (Some(c), None) = (fc.next(), fc.next()) else {
                    return Err(format!("`.{name}` fills with one character, not {fill:?}"));
                };
                let len = t.chars().count();
                let pad: String = std::iter::repeat_n(c, width.saturating_sub(len)).collect();
                Value::String(if name == "pad_start" {
                    pad + t
                } else {
                    format!("{t}{pad}")
                })
            }
            "shortened" => {
                let n = int_arg(0)?.max(0) as usize;
                if t.chars().count() <= n {
                    Value::String(t.into())
                } else if n == 0 {
                    Value::String(String::new())
                } else {
                    let kept: String = t.chars().take(n - 1).collect();
                    Value::String(format!("{}…", kept.trim_end()))
                }
            }
            "capitalized" => {
                let mut cs = t.chars();
                Value::String(match cs.next() {
                    Some(c) => c.to_uppercase().collect::<String>() + cs.as_str(),
                    None => String::new(),
                })
            }
            "line_count" => Value::from(t.lines().count() as i64),
            "sha256" | "sha384" | "sha512" | "sha1" | "md5" => {
                use sha2::Digest;
                let of = t.as_bytes();
                let d: Vec<u8> = match name {
                    "sha256" => sha2::Sha256::digest(of).to_vec(),
                    "sha384" => sha2::Sha384::digest(of).to_vec(),
                    "sha512" => sha2::Sha512::digest(of).to_vec(),
                    "md5" => md5::Md5::digest(of).to_vec(),
                    _ => {
                        let sha1 = &ring::digest::SHA1_FOR_LEGACY_USE_ONLY;
                        ring::digest::digest(sha1, of).as_ref().to_vec()
                    }
                };
                Value::String(d.iter().map(|b| format!("{b:02x}")).collect())
            }
            "to_base64" => {
                use base64::Engine;
                Value::String(base64::engine::general_purpose::STANDARD.encode(t.as_bytes()))
            }
            "from_base64" => {
                use base64::Engine;
                some(
                    base64::engine::general_purpose::STANDARD
                        .decode(t.trim().as_bytes())
                        .ok()
                        .and_then(|b| String::from_utf8(b).ok())
                        .map(Value::String),
                )
            }
            "url_encoded" => Value::String(
                t.bytes()
                    .map(|b| match b {
                        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                            (b as char).to_string()
                        }
                        _ => format!("%{b:02X}"),
                    })
                    .collect(),
            ),
            "url_decoded" => some(url_decode(t).map(Value::String)),
            "count_of" => {
                let needle = text_arg(0)?;
                Value::from(if needle.is_empty() {
                    0
                } else {
                    t.matches(&needle).count()
                })
            }
            "repeat" => {
                let n = usize::try_from(int_arg(0)?)
                    .map_err(|_| "`.repeat` takes a number from 0".to_string())?;
                if t.len().saturating_mul(n) > 1_000_000 {
                    return Err("`.repeat`: the text would be over a million characters".into());
                }
                Value::String(t.repeat(n))
            }
            "labelled" => lib("labelled", vec![recv.clone(), args[0].clone()])?,
            "add_days" => lib("add_days", vec![recv.clone(), args[0].clone()])?,
            "days_until" => lib("days_between", vec![recv.clone(), args[0].clone()])?,
            "weekday" => lib("weekday", vec![recv.clone()])?,
            n if crate::dates::NAMES.contains(&n) => crate::dates::call(n, t, args)?,
            _ => return Err(format!("a text has no `.{name}`")),
        });
    }
    if let Some(n) = recv.as_i64() {
        let big = || format!("`.{name}`: the number is too large");
        return Ok(match name {
            "to_number" => recv.clone(),
            "abs" => Value::from(n.checked_abs().ok_or_else(big)?),
            "signum" => Value::from(n.signum()),
            "is_zero" => Value::Bool(n == 0),
            "is_positive" => Value::Bool(n > 0),
            "is_negative" => Value::Bool(n < 0),
            "is_even" => Value::Bool(n % 2 == 0),
            "is_odd" => Value::Bool(n % 2 != 0),
            "pow" => lib("pow", vec![recv.clone(), args[0].clone()])?,
            "div_round" => lib("div_round", vec![recv.clone(), args[0].clone()])?,
            "min" => Value::from(n.min(int_arg(0)?)),
            "max" => Value::from(n.max(int_arg(0)?)),
            "clamp" => {
                let (lo, hi) = (int_arg(0)?, int_arg(1)?);
                if lo > hi {
                    return Err(format!("`.clamp({lo}, {hi})`: the least is above the most"));
                }
                Value::from(n.clamp(lo, hi))
            }
            "to_decimal" => lib("decimal", vec![recv.clone(), args[0].clone()])?,
            "to_grouped" => lib("grouped", vec![recv.clone(), args[0].clone()])?,
            "to_money" => lib("grouped", vec![recv.clone(), Value::from(2)])?,
            "padded" => lib("padded", vec![recv.clone(), args[0].clone()])?,
            _ => return Err(format!("a number has no `.{name}`")),
        });
    }
    if let Value::Array(items) = recv {
        return Ok(match name {
            "is_empty" => Value::Bool(items.is_empty()),
            "enumerate" => Value::Array(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, x)| Value::Array(vec![Value::from(i as i64 + 1), x.clone()]))
                    .collect(),
            ),
            "flatten" => {
                let mut out = vec![];
                for x in items {
                    match x {
                        Value::Array(inner) => out.extend(inner.iter().cloned()),
                        other => {
                            return Err(format!(
                                "`.flatten` takes a list of lists, and holds {other}"
                            ))
                        }
                    }
                }
                Value::Array(out)
            }
            "windows" => {
                let n = usize::try_from(int_arg(0)?)
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("`.windows` takes a number from 1")?;
                Value::Array(items.windows(n).map(|c| Value::Array(c.to_vec())).collect())
            }
            "slice" => {
                let from = int_arg(0)?;
                if from < 1 {
                    return Err(format!("`.slice` counts from 1, not {from}"));
                }
                Value::Array(
                    items
                        .iter()
                        .skip(from as usize - 1)
                        .take(int_arg(1)?.max(0) as usize)
                        .cloned()
                        .collect(),
                )
            }
            "take_last" => {
                let n = int_arg(0)?.max(0) as usize;
                Value::Array(items[items.len().saturating_sub(n)..].to_vec())
            }
            "intersect" | "minus" | "union" => {
                let other = args[0].as_array().cloned().unwrap_or_default();
                let mut out: Vec<Value> = vec![];
                match name {
                    "intersect" => {
                        for x in items {
                            if other.contains(x) && !out.contains(x) {
                                out.push(x.clone());
                            }
                        }
                    }
                    "minus" => {
                        out = items
                            .iter()
                            .filter(|x| !other.contains(x))
                            .cloned()
                            .collect()
                    }
                    _ => {
                        for x in items.iter().chain(other.iter()) {
                            if !out.contains(x) {
                                out.push(x.clone());
                            }
                        }
                    }
                }
                Value::Array(out)
            }
            "average" if items.iter().any(Value::is_f64) => {
                let ns = items.iter().map(Num::read).collect::<Result<Vec<_>, _>>()?;
                some(crate::number::average(&ns)?.map(|n| n.value()))
            }
            "average" => {
                let ns: Vec<i64> = items.iter().filter_map(Value::as_i64).collect();
                if ns.is_empty() {
                    Value::Null
                } else {
                    let total: i128 = ns.iter().map(|n| *n as i128).sum();
                    let n = ns.len() as i128;
                    let q = total / n;
                    let r = total % n;
                    let rounded = if 2 * r.abs() >= n {
                        q + total.signum()
                    } else {
                        q
                    };
                    Value::from(rounded as i64)
                }
            }
            "chunks" => {
                let n = usize::try_from(int_arg(0)?)
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("`.chunks` takes a number from 1")?;
                Value::Array(items.chunks(n).map(|c| Value::Array(c.to_vec())).collect())
            }
            "chunks_by_bytes" => {
                let most = usize::try_from(int_arg(0)?)
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("`.chunks_by_bytes` takes a number from 1")?;
                let mut all: Vec<Vec<Value>> = vec![];
                // The brackets, and a comma before each item but the first.
                let mut size = 0;
                for item in items {
                    let own = item.to_string().len();
                    match all.last_mut() {
                        Some(last) if size + 1 + own <= most => {
                            last.push(item.clone());
                            size += 1 + own;
                        }
                        _ => {
                            all.push(vec![item.clone()]);
                            size = 2 + own;
                        }
                    }
                }
                Value::Array(all.into_iter().map(Value::Array).collect())
            }
            "min" | "max" if items.first().is_some_and(Value::is_object) => {
                let all = items
                    .iter()
                    .map(Money::read)
                    .collect::<Result<Vec<_>, _>>()?;
                let all = crate::money::sorted(all)?;
                some(
                    if name == "min" {
                        all.first()
                    } else {
                        all.last()
                    }
                    .cloned(),
                )
            }
            "min" | "max" if items.iter().any(Value::is_f64) => {
                let mut ns = items.iter().map(Num::read).collect::<Result<Vec<_>, _>>()?;
                ns.sort_by(|a, b| a.order(b));
                some(if name == "min" { ns.first() } else { ns.last() }.map(Num::value))
            }
            "min" | "max" => {
                let ns: Vec<i64> = items.iter().filter_map(Value::as_i64).collect();
                let pick = if name == "min" {
                    ns.iter().min()
                } else {
                    ns.iter().max()
                };
                some(pick.map(|v| Value::from(*v)))
            }
            _ => return Err(format!("a list has no `.{name}`")),
        });
    }
    Err(format!("`.{name}` cannot be asked of {recv}"))
}

/// How long an IBAN is in each country that has them (ISO 13616).
const IBAN_LENGTHS: &[(&str, usize)] = &[
    ("AD", 24),
    ("AE", 23),
    ("AL", 28),
    ("AT", 20),
    ("AZ", 28),
    ("BA", 20),
    ("BE", 16),
    ("BG", 22),
    ("BH", 22),
    ("BI", 27),
    ("BR", 29),
    ("BY", 28),
    ("CH", 21),
    ("CR", 22),
    ("CY", 28),
    ("CZ", 24),
    ("DE", 22),
    ("DJ", 27),
    ("DK", 18),
    ("DO", 28),
    ("EE", 20),
    ("EG", 29),
    ("ES", 24),
    ("FI", 18),
    ("FK", 18),
    ("FO", 18),
    ("FR", 27),
    ("GB", 22),
    ("GE", 22),
    ("GI", 23),
    ("GL", 18),
    ("GR", 27),
    ("GT", 28),
    ("HR", 21),
    ("HU", 28),
    ("IE", 22),
    ("IL", 23),
    ("IQ", 23),
    ("IS", 26),
    ("IT", 27),
    ("JO", 30),
    ("KW", 30),
    ("KZ", 20),
    ("LB", 28),
    ("LC", 32),
    ("LI", 21),
    ("LT", 20),
    ("LU", 20),
    ("LV", 21),
    ("LY", 25),
    ("MC", 27),
    ("MD", 24),
    ("ME", 22),
    ("MK", 19),
    ("MN", 20),
    ("MR", 27),
    ("MT", 31),
    ("MU", 30),
    ("NI", 28),
    ("NL", 18),
    ("NO", 15),
    ("OM", 23),
    ("PK", 24),
    ("PL", 28),
    ("PS", 29),
    ("PT", 25),
    ("QA", 29),
    ("RO", 24),
    ("RS", 22),
    ("RU", 33),
    ("SA", 24),
    ("SC", 31),
    ("SD", 18),
    ("SE", 24),
    ("SI", 19),
    ("SK", 24),
    ("SM", 27),
    ("SO", 23),
    ("ST", 25),
    ("SV", 28),
    ("TL", 23),
    ("TN", 24),
    ("TR", 26),
    ("UA", 29),
    ("VA", 22),
    ("VG", 24),
    ("XK", 20),
    ("YE", 30),
];

/// The IBAN a text is, spaces and dashes aside, in capitals; None when its
/// length is not its country's or its check digits do not hold.
pub fn iban(t: &str) -> Option<String> {
    let s: String = t
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_uppercase();
    if s.len() < 5 || !s.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let (country, check) = (&s[..2], &s[2..4]);
    let len = IBAN_LENGTHS.iter().find(|(c, _)| *c == country)?.1;
    if s.len() != len || !check.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    // The four first characters put last, each letter a number (A is 10):
    // what the whole makes, divided by 97, leaves 1.
    let mut rest = 0u32;
    for c in s[4..].chars().chain(s[..4].chars()) {
        let v = c.to_digit(36)?;
        rest = if v >= 10 {
            (rest * 100 + v) % 97
        } else {
            (rest * 10 + v) % 97
        };
    }
    (rest == 1).then_some(s)
}

/// The first IBAN a text writes, however it spaces it.
fn iban_in(t: &str) -> Option<String> {
    let chars: Vec<char> = t.chars().collect();
    for start in 0..chars.len() {
        // Where one may begin: two capitals or small letters, then two digits,
        // not inside a word.
        let at = |i: usize| chars.get(start + i).copied().unwrap_or(' ');
        if !(at(0).is_ascii_alphabetic() && at(1).is_ascii_alphabetic())
            || !(at(2).is_ascii_digit() && at(3).is_ascii_digit())
            || (start > 0 && chars[start - 1].is_ascii_alphanumeric())
        {
            continue;
        }
        let mut compact = String::new();
        for &c in &chars[start..] {
            if c.is_ascii_alphanumeric() {
                compact.push(c);
            } else if c != ' ' && c != '-' {
                break;
            }
            if compact.len() > 34 {
                break;
            }
            if let Some(found) = iban(&compact) {
                return Some(found);
            }
        }
    }
    None
}

/// The currencies a text mentions, by code, each once.
const CODES: &[&str] = &[
    "EUR", "USD", "GBP", "CHF", "JPY", "CNY", "CAD", "AUD", "NZD", "SEK", "NOK", "DKK", "PLN",
    "CZK", "HUF", "RON", "BGN", "ISK", "TRY", "INR", "BRL", "MXN", "ZAR", "SGD", "HKD", "KRW",
    "AED", "SAR", "ILS", "MAD", "TND", "XOF", "XAF",
];

fn currencies(t: &str) -> Vec<&'static str> {
    let mut found: Vec<(usize, &'static str)> = vec![];
    for (i, c) in t.char_indices() {
        let code = match c {
            '€' => Some("EUR"),
            '£' => Some("GBP"),
            '¥' => Some("JPY"),
            '₹' => Some("INR"),
            // `$` alone is a dollar of the United States; `CA$`, `A$` and
            // the like are others, read by their codes below.
            '$' if !t[..i].ends_with(|p: char| p.is_ascii_alphabetic()) => Some("USD"),
            _ => None,
        };
        if let Some(code) = code {
            found.push((i, code));
        }
    }
    let bytes = t.as_bytes();
    for code in CODES {
        let mut from = 0;
        while let Some(k) = t[from..].find(code) {
            let at = from + k;
            let before = at == 0 || !bytes[at - 1].is_ascii_alphabetic();
            let after = bytes.get(at + 3).is_none_or(|b| !b.is_ascii_alphabetic());
            if before && after {
                found.push((at, code));
            }
            from = at + 3;
        }
    }
    for (prefix, code) in [
        ("CA$", "CAD"),
        ("A$", "AUD"),
        ("NZ$", "NZD"),
        ("HK$", "HKD"),
        ("S$", "SGD"),
        ("US$", "USD"),
    ] {
        for (at, _) in t.match_indices(prefix) {
            if at == 0 || !bytes[at - 1].is_ascii_alphabetic() {
                found.push((at, code));
            }
        }
    }
    found.sort();
    let mut out = vec![];
    for (_, c) in found {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

trait DigitsOnly {
    fn is_digits_only(&self) -> bool;
}

impl DigitsOnly for str {
    fn is_digits_only(&self) -> bool {
        !self.is_empty() && self.chars().all(|c| c.is_ascii_digit())
    }
}

/// A pattern, as the `regex` crate reads it, held to a size: a pattern is
/// a program's or a model's, and its search must stay in proportion to the
/// text. The last few are kept, compiled.
pub fn pattern(p: &str) -> Result<regex::Regex, String> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static KEPT: std::sync::OnceLock<Mutex<HashMap<String, regex::Regex>>> =
        std::sync::OnceLock::new();
    let kept = KEPT.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(re) = kept.lock().ok().and_then(|k| k.get(p).cloned()) {
        return Ok(re);
    }
    let re = regex::RegexBuilder::new(p)
        .size_limit(1 << 23)
        .dfa_size_limit(1 << 23)
        .build()
        .map_err(|e| pattern_error(p, &e))?;
    if let Ok(mut k) = kept.lock() {
        if k.len() > 256 {
            k.clear();
        }
        k.insert(p.to_string(), re.clone());
    }
    Ok(re)
}

/// Why a pattern cannot be read, in a line.
pub fn pattern_error(p: &str, e: &regex::Error) -> String {
    let why = match e {
        regex::Error::CompiledTooBig(_) => "it is too large: a class of many letters (`\\w`, `\\d`, `.` with `(?s)`) repeated many times counts each of them (`[a-z0-9-]{0,61}` is far smaller)".to_string(),
        other => other
            .to_string()
            .lines()
            .filter(|l| l.trim_start().starts_with("error:"))
            .map(|l| {
                l.trim_start()
                    .trim_start_matches("error:")
                    .trim()
                    .to_string()
            })
            .next()
            .unwrap_or_else(|| other.to_string()),
    };
    format!("the pattern {p:?} cannot be read: {why} (a regular expression, as Rust's regex reads it: no look-around, no back-references)")
}

/// The text `%XX` and `+` stand for, if it is UTF-8 once read.
pub(crate) fn url_decode(t: &str) -> Option<String> {
    let b = t.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(h, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The members that read their first value as a pattern.
pub const PATTERNS: [&str; 6] = [
    "matches",
    "find_all",
    "capture",
    "captures",
    "replace_all",
    "split_by",
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ask(name: &str, recv: Value, args: &[Value]) -> Value {
        call(name, &recv, args)
            .expect("a member")
            .expect("an answer")
    }

    #[test]
    fn texts_turn_into_numbers_dates_and_answers() {
        assert_eq!(ask("to_cents", json!("1 060,00 €"), &[]), json!(106000));
        assert_eq!(ask("to_cents", json!("no amount"), &[]), Value::Null);
        assert_eq!(ask("to_scaled", json!("1.5"), &[json!(2)]), json!(150));
        assert_eq!(
            ask("to_date", json!("Date : 8 mars 2027"), &[]),
            json!("2027-03-08")
        );
        assert_eq!(ask("to_int", json!(" 42 "), &[]), json!(42));
        assert_eq!(ask("digits", json!("CHF 1'250.50"), &[]), json!("125050"));
        assert_eq!(ask("is_digits", json!("0042"), &[]), json!(true));
        assert_eq!(ask("is_digits", json!(""), &[]), json!(false));
        assert_eq!(ask("is_decimal", json!("18.50"), &[json!(2)]), json!(true));
        assert_eq!(ask("is_decimal", json!("1.555"), &[json!(2)]), json!(false));
        assert_eq!(ask("is_decimal", json!("5."), &[json!(2)]), json!(false));
        assert_eq!(ask("is_decimal", json!("12"), &[json!(2)]), json!(true));
        assert_eq!(
            ask("without", json!("1'060,00"), &[json!("',.")]),
            json!("106000")
        );
        assert_eq!(ask("is_date", json!("2027-02-30"), &[]), json!(false));
        assert_eq!(
            ask("is_email", json!("compta@corvel.example"), &[]),
            json!(true)
        );
        assert_eq!(ask("is_upper", json!("JURA IMPORTS AG"), &[]), json!(true));
        assert_eq!(
            ask(
                "currencies",
                json!("£1,340.00 (EUR 1,567.80), not EUROPE"),
                &[]
            ),
            json!(["GBP", "EUR"])
        );
        assert_eq!(
            ask("currencies", json!("Total: CHF 1'250.50 or US$ 1,300"), &[]),
            json!(["CHF", "USD"])
        );
        assert_eq!(ask("currencies", json!("CA$ 20"), &[]), json!(["CAD"]));
        assert_eq!(
            ask("is_iban", json!("GB82 WEST 1234 5698 7654 32"), &[]),
            json!(true)
        );
        assert_eq!(
            ask("is_iban", json!("GB82 WEST 1234 5698 7654 33"), &[]),
            json!(false)
        );
        assert_eq!(
            ask("is_iban", json!("FR14 2004 1010 0505 0001 3M02 606"), &[]),
            json!(true)
        );
        assert_eq!(
            ask("is_iban", json!("CH93 0076 2011 6238 5295 7"), &[]),
            json!(true)
        );
        assert_eq!(
            ask(
                "to_iban",
                json!("Pay to IBAN: de89 3704 0044 0532 0130 00, thank you"),
                &[]
            ),
            json!("DE89370400440532013000")
        );
        assert_eq!(ask("to_iban", json!("no bank details"), &[]), Value::Null);
        assert_eq!(
            ask("iban_country", json!("DE89370400440532013000"), &[]),
            json!("DE")
        );
        assert_eq!(
            ask("iban_printed", json!("DE89370400440532013000"), &[]),
            json!("DE89 3704 0044 0532 0130 00")
        );
        assert_eq!(
            ask("find", json!("été en août"), &[json!("août")]),
            json!(8)
        );
        assert_eq!(
            ask("strip_prefix", json!("PO-3101"), &[json!("PO-")]),
            json!("3101")
        );
        assert_eq!(
            ask(
                "labelled",
                json!("From: x\nReceived: 2027-03-09"),
                &[json!("Received")]
            ),
            json!("2027-03-09")
        );
        assert_eq!(
            ask("add_days", json!("2027-03-30"), &[json!(15)]),
            json!("2027-04-14")
        );
        assert_eq!(
            ask("days_until", json!("2027-03-08"), &[json!("2027-04-05")]),
            json!(28)
        );
    }

    #[test]
    fn numbers_and_lists_answer_like_rust() {
        assert_eq!(ask("to_money", json!(492009), &[]), json!("4,920.09"));
        assert_eq!(ask("to_decimal", json!(-5), &[json!(2)]), json!("-0.05"));
        assert_eq!(ask("padded", json!(7), &[json!(2)]), json!("07"));
        assert_eq!(
            ask("div_round", json!(1536444), &[json!(10)]),
            json!(153644)
        );
        assert_eq!(ask("clamp", json!(12), &[json!(0), json!(10)]), json!(10));
        assert_eq!(ask("is_even", json!(4), &[]), json!(true));
        assert_eq!(ask("max", json!([3, 9, 2]), &[]), json!(9));
        assert_eq!(ask("min", json!([]), &[]), Value::Null);
        assert_eq!(ask("is_empty", json!([]), &[]), json!(true));
        assert_eq!(
            ask("enumerate", json!(["a", "b"]), &[]),
            json!([[1, "a"], [2, "b"]])
        );
        assert_eq!(ask("flatten", json!([[1], [2, 3]]), &[]), json!([1, 2, 3]));
        assert_eq!(
            ask("chunks", json!([1, 2, 3]), &[json!(2)]),
            json!([[1, 2], [3]])
        );
        assert_eq!(
            ask("to_json", json!({"a": [1, "b"]}), &[]),
            json!("{\n  \"a\": [\n    1,\n    \"b\"\n  ]\n}")
        );
        assert_eq!(ask("to_text", json!(12), &[]), json!("12"));
    }
}
