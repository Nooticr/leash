//! Which language a text is written in, worked out the same way on every
//! machine, with no model and no network.
//!
//! A text in a script of its own (Cyrillic, Greek, Hangul, kana, Han, Arabic,
//! Hebrew, Devanagari, Thai) is told by the script. A text in the Latin
//! script is told by its function words: the language whose little words
//! (`the`, `und`, `pour`, `och`) it holds most, if it holds at least two
//! and more than any other. A text too short or too mixed to tell is `und`,
//! as BCP 47 spells "undetermined".
//!
//! This is a check a program can lean on to catch a reply in the wrong
//! language, not a classifier: it does not tell Norwegian from Danish, and it
//! does not read a language it has no list for. `persona { language: de }`
//! holds a reply to German with it.

/// The codes it can tell, and what an agent is told to write in.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("de", "German"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("sv", "Swedish"),
    ("fi", "Finnish"),
    ("ru", "Russian"),
    ("el", "Greek"),
    ("ja", "Japanese"),
    ("zh", "Chinese"),
    ("ko", "Korean"),
    ("ar", "Arabic"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("th", "Thai"),
];

/// The English name of a language code.
pub fn name_of(code: &str) -> Option<&'static str> {
    LANGUAGES.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

/// The codes, for a message.
pub fn codes() -> String {
    LANGUAGES
        .iter()
        .map(|(c, _)| *c)
        .collect::<Vec<_>>()
        .join(", ")
}

const WORDS: &[(&str, &[&str])] = &[
    (
        "en",
        &[
            "the", "and", "of", "to", "is", "are", "you", "your", "that", "this", "with", "for",
            "not", "have", "will", "can", "please", "we", "our", "it", "in", "on", "be", "was",
            "from", "as", "at", "by", "or", "if", "but", "my", "they", "would", "thank", "thanks",
            "hello", "has", "been", "which", "about", "how", "what",
        ],
    ),
    (
        "de",
        &[
            "der", "die", "das", "und", "ist", "nicht", "ich", "sie", "wir", "ein", "eine", "mit",
            "für", "von", "zu", "den", "dem", "des", "auf", "wird", "werden", "haben", "hat",
            "sind", "ihre", "ihr", "bitte", "danke", "vielen", "auch", "aber", "wenn", "oder",
            "bei", "nach", "wie", "mein", "uns", "kann", "können", "noch", "nur", "sehr", "hallo",
            "guten", "ihnen", "gerne", "bin", "ihrer", "im", "zum",
        ],
    ),
    (
        "fr",
        &[
            "le", "la", "les", "des", "du", "de", "et", "est", "un", "une", "pour", "que", "qui",
            "dans", "ne", "pas", "vous", "nous", "je", "il", "elle", "sur", "avec", "au", "aux",
            "ce", "cette", "votre", "vos", "sont", "être", "avoir", "merci", "bonjour", "plus",
            "très", "mais", "ou", "par", "nos", "suis", "ai", "à", "en",
        ],
    ),
    (
        "es",
        &[
            "el", "los", "las", "de", "y", "que", "en", "un", "una", "es", "no", "por", "con",
            "para", "su", "sus", "se", "lo", "como", "más", "pero", "está", "son", "gracias",
            "hola", "usted", "nuestro", "nos", "le", "al", "del", "muy", "también", "soy", "tengo",
            "puede",
        ],
    ),
    (
        "it",
        &[
            "il",
            "lo",
            "gli",
            "le",
            "di",
            "che",
            "è",
            "un",
            "una",
            "per",
            "con",
            "non",
            "sono",
            "del",
            "della",
            "dei",
            "delle",
            "nel",
            "nella",
            "grazie",
            "ciao",
            "buongiorno",
            "anche",
            "più",
            "come",
            "ma",
            "suo",
            "vostro",
            "siamo",
            "abbiamo",
            "ho",
            "mi",
            "può",
        ],
    ),
    (
        "pt",
        &[
            "os", "as", "de", "que", "em", "um", "uma", "é", "não", "para", "com", "por", "do",
            "da", "dos", "das", "no", "na", "obrigado", "obrigada", "olá", "você", "seu", "sua",
            "mais", "muito", "também", "são", "nosso", "pode", "estou",
        ],
    ),
    (
        "nl",
        &[
            "de", "het", "een", "en", "van", "is", "dat", "niet", "op", "te", "voor", "met",
            "zijn", "ik", "je", "u", "wij", "we", "uw", "ook", "maar", "als", "bij", "naar",
            "hallo", "bedankt", "dank", "graag", "kunnen", "wordt", "deze", "heb",
        ],
    ),
    (
        "sv",
        &[
            "och", "att", "det", "är", "en", "ett", "som", "på", "för", "inte", "med", "jag", "vi",
            "du", "ni", "har", "den", "av", "till", "om", "men", "tack", "hej", "kan", "vår",
            "våra", "mycket", "också",
        ],
    ),
    (
        "fi",
        &[
            "ja", "on", "ei", "että", "se", "olla", "ovat", "en", "me", "te", "hän", "tämä",
            "mutta", "kuin", "tai", "jos", "kiitos", "hei", "voi", "myös", "meidän", "teidän",
            "sinun", "minun", "ole", "oli", "sen", "niin", "kun",
        ],
    ),
];

fn script(c: char) -> Option<&'static str> {
    Some(match c as u32 {
        0x0400..=0x052F => "ru",
        0x0370..=0x03FF | 0x1F00..=0x1FFF => "el",
        0x3040..=0x30FF => "ja",
        0xAC00..=0xD7AF | 0x1100..=0x11FF => "ko",
        0x4E00..=0x9FFF | 0x3400..=0x4DBF => "zh",
        0x0600..=0x06FF | 0x0750..=0x077F => "ar",
        0x0590..=0x05FF => "he",
        0x0900..=0x097F => "hi",
        0x0E00..=0x0E7F => "th",
        _ => return None,
    })
}

/// The language of a text: a code of [`LANGUAGES`], or `und`.
pub fn detect(text: &str) -> &'static str {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return "und";
    }
    let mut own: std::collections::HashMap<&'static str, usize> = Default::default();
    for c in &letters {
        if let Some(s) = script(*c) {
            *own.entry(s).or_default() += 1;
        }
    }
    let scripted: usize = own.values().sum();
    if scripted * 2 > letters.len() {
        // Kana in a text of Han is Japanese.
        if own.contains_key("ja") && own.contains_key("zh") {
            return "ja";
        }
        let best = own
            .iter()
            .max_by_key(|(code, n)| (**n, *code))
            .map(|(c, _)| *c);
        return best.unwrap_or("und");
    }
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    let mut scores: Vec<(&'static str, usize)> = WORDS
        .iter()
        .map(|(code, list)| (*code, words.iter().filter(|w| list.contains(w)).count()))
        .collect();
    scores.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let (best, second) = (scores[0], scores[1]);
    if best.1 >= 2 && best.1 > second.1 {
        best.0
    } else {
        "und"
    }
}

/// Whether a text is not in another language than `code`: it is in it, or
/// it is too short or too mixed to be told.
pub fn in_language(text: &str, code: &str) -> bool {
    let found = detect(text);
    found == code || found == "und"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_languages_apart() {
        assert_eq!(
            detect("Ich bin ein KI-Assistent und helfe Ihnen gerne bei Ihrer Anfrage."),
            "de"
        );
        assert_eq!(
            detect("Thank you for your message, we will reply to you with the details."),
            "en"
        );
        assert_eq!(
            detect("Merci pour votre message, nous vous répondons dans les plus brefs délais."),
            "fr"
        );
        assert_eq!(
            detect("Gracias por su mensaje, le responderemos con los detalles."),
            "es"
        );
        assert_eq!(detect("Привет, мир, как дела"), "ru");
        assert_eq!(detect("こんにちは、元気ですか"), "ja");
        assert_eq!(detect("你好，世界"), "zh");
        assert_eq!(detect("ok"), "und");
        assert_eq!(detect("12345"), "und");
    }

    #[test]
    fn a_text_too_short_to_tell_is_not_the_wrong_language() {
        assert!(in_language("Danke!", "de"));
        assert!(!in_language(
            "Thank you for your message, we will reply to you.",
            "de"
        ));
    }
}
