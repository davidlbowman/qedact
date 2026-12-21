//! Presidio's generic recognizers (`predefined_recognizers/generic`), with their patterns, scores
//! and context words as the old deployment had them.

use crate::recognizer::{Check, Needs, Pattern, Recognizer};
use crate::validate;

const DIGIT: Needs = Needs::Digit;

pub fn email() -> Recognizer {
    Recognizer {
        name: "EmailRecognizer",
        entity: "EMAIL_ADDRESS",
        patterns: vec![Pattern::new(
            r"\b((([!#$%&'*+\-/=?^_`{|}~\w])|([!#$%&'*+\-/=?^_`{|}~\w][!#$%&'*+\-/=?^_`{|}~\.\w]{0,}[!#$%&'*+\-/=?^_`{|}~\w]))[@]\w+(?:-+\w+)*(?:\.\w+(?:-+\w+)*)+)\b",
            0.5,
            Needs::Byte(b"@"),
        )],
        context: &["email"],
        check: Check::Domain,
    }
}

pub fn ip() -> Recognizer {
    const V4: &str = r"(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)";
    let colon = Needs::Byte(b":");
    Recognizer {
        name: "IpRecognizer",
        entity: "IP_ADDRESS",
        patterns: vec![
            Pattern::new(
                &format!(r"(?<![\w:])::(?:ffff(?::0{{1,4}})?:)?(?:{V4}\.){{3}}{V4}(?:/(?:12[0-8]|1[01]\d|[1-9]?\d))?\b"),
                0.6,
                colon,
            ),
            Pattern::new(
                &format!(r"(?<![\w:])(?:(?:[0-9A-Fa-f]{{1,4}}:){{1,5}}:(?:[0-9A-Fa-f]{{1,4}}:){{0,4}}|(?:[0-9A-Fa-f]{{1,4}}:){{6}})(?:{V4}\.){{3}}{V4}(?:/(?:12[0-8]|1[01]\d|[1-9]?\d))?\b"),
                0.6,
                colon,
            ),
            Pattern::new(
                &format!(r"\b{V4}\.{V4}\.{V4}\.{V4}(?:/(?:[0-2]?\d|3[0-2]))?\b"),
                0.6,
                Needs::Byte(b"."),
            ),
            Pattern::new(
                r"(?<![\w:])(?:(?:[0-9A-Fa-f]{1,4}:){7}[0-9A-Fa-f]{1,4}|(?:[0-9A-Fa-f]{1,4}:){1,7}:|:(?::[0-9A-Fa-f]{1,4}){1,7}|(?:[0-9A-Fa-f]{1,4}:){1,6}:[0-9A-Fa-f]{1,4}|(?:[0-9A-Fa-f]{1,4}:){1,5}(?::[0-9A-Fa-f]{1,4}){1,2}|(?:[0-9A-Fa-f]{1,4}:){1,4}(?::[0-9A-Fa-f]{1,4}){1,3}|(?:[0-9A-Fa-f]{1,4}:){1,3}(?::[0-9A-Fa-f]{1,4}){1,4}|(?:[0-9A-Fa-f]{1,4}:){1,2}(?::[0-9A-Fa-f]{1,4}){1,5}|[0-9A-Fa-f]{1,4}:(?::[0-9A-Fa-f]{1,4}){1,6}|:(?::[0-9A-Fa-f]{1,4}){1,6})(?:%[0-9a-zA-Z]+)?(?:/(?:12[0-8]|1[01]\d|[1-9]?\d))?(?![\w:]|\.\d)",
                0.6,
                colon,
            ),
            Pattern::new(r"(?<![\w:])::(?:/(?:12[0-8]|1[01]\d|[1-9]?\d))?(?![\w:])", 0.1, colon),
        ],
        context: &["ip", "ipv4", "ipv6"],
        check: Check::Invalidate(validate::ip_invalid),
    }
}

pub fn url() -> Recognizer {
    let base = include_str!("url_base.txt");
    let dot = Needs::Byte(b".");
    Recognizer {
        name: "UrlRecognizer",
        entity: "URL",
        patterns: vec![
            Pattern::new(&format!("(?i)(?:https?://){}", base), 0.6, Needs::Word(&["http"])),
            Pattern::new(&format!("(?i){}", base), 0.5, dot),
            Pattern::new(&format!(r#"(?i)["'](https?://{})["']"#, base), 0.6, Needs::Word(&["http"])),
            Pattern::new(&format!(r#"(?i)["']({})["']"#, base), 0.5, Needs::Byte(b"\"'")),
        ],
        context: &["url", "website", "link"],
        check: Check::None,
    }
}

pub fn date() -> Recognizer {
    const MONTHS: &str = "(JAN|FEB|MAR|APR|MAY|JUN|JUL|AUG|SEP|OCT|NOV|DEC)";
    let patterns = vec![
        Pattern::new(
            r"\b(?:(\d{4}-(?:0[1-9]|1[0-2])-(?:0[1-9]|[12]\d|3[01])T[0-2]\d:[0-5]\d:[0-5]\d\.\d+([+-][0-2]\d:[0-5]\d|Z))|(\d{4}-(?:0[1-9]|1[0-2])-(?:0[1-9]|[12]\d|3[01])T[0-2]\d:[0-5]\d:[0-5]\d([+-][0-2]\d:[0-5]\d|Z))|(\d{4}-(?:0[1-9]|1[0-2])-(?:0[1-9]|[12]\d|3[01])T[0-2]\d:[0-5]\d([+-][0-2]\d:[0-5]\d|Z)))\b",
            0.8,
            DIGIT,
        ),
        Pattern::new(r"\b(([1-9]|0[1-9]|1[0-2])/([1-9]|0[1-9]|[1-2][0-9]|3[0-1])/(\d{4}|\d{2}))\b", 0.6, DIGIT),
        Pattern::new(r"\b(([1-9]|0[1-9]|[1-2][0-9]|3[0-1])/([1-9]|0[1-9]|1[0-2])/(\d{4}|\d{2}))\b", 0.6, DIGIT),
        Pattern::new(r"\b(\d{4}/([1-9]|0[1-9]|1[0-2])/([1-9]|0[1-9]|[1-2][0-9]|3[0-1]))\b", 0.6, DIGIT),
        Pattern::new(r"\b(([1-9]|0[1-9]|1[0-2])-([1-9]|0[1-9]|[1-2][0-9]|3[0-1])-\d{4})\b", 0.6, DIGIT),
        Pattern::new(r"\b(([1-9]|0[1-9]|[1-2][0-9]|3[0-1])-([1-9]|0[1-9]|1[0-2])-\d{4})\b", 0.6, DIGIT),
        Pattern::new(r"\b(\d{4}-([1-9]|0[1-9]|1[0-2])-([1-9]|0[1-9]|[1-2][0-9]|3[0-1]))\b", 0.6, DIGIT),
        Pattern::new(r"\b(([1-9]|0[1-9]|[1-2][0-9]|3[0-1])\.([1-9]|0[1-9]|1[0-2])\.(\d{4}|\d{2}))\b", 0.6, DIGIT),
        Pattern::new(&format!(r"\b(([1-9]|0[1-9]|[1-2][0-9]|3[0-1])-{MONTHS}-(\d{{4}}|\d{{2}}))\b"), 0.6, DIGIT),
        Pattern::new(&format!(r"\b({MONTHS}-(\d{{4}}|\d{{2}}))\b"), 0.6, DIGIT),
        Pattern::new(&format!(r"\b(([1-9]|0[1-9]|[1-2][0-9]|3[0-1])-{MONTHS})\b"), 0.6, DIGIT),
        Pattern::new(r"\b(([1-9]|0[1-9]|1[0-2])/\d{4})\b", 0.2, DIGIT),
        Pattern::new(r"\b(([1-9]|0[1-9]|1[0-2])/\d{2})\b", 0.1, DIGIT),
    ];
    Recognizer { name: "DateRecognizer", entity: "DATE_TIME", patterns, context: &["date", "birthday"], check: Check::None }
}

/// Presidio's first pattern repeats its separator with the backreference `\1`, which this
/// crate's regexes lack. The two alternatives here, one per separator, match the same texts.
pub fn mac() -> Recognizer {
    Recognizer {
        name: "MacAddressRecognizer",
        entity: "MAC_ADDRESS",
        patterns: vec![
            Pattern::new(
                r"\b(?:[0-9A-Fa-f]{2}:(?:[0-9A-Fa-f]{2}:){4}|[0-9A-Fa-f]{2}-(?:[0-9A-Fa-f]{2}-){4})[0-9A-Fa-f]{2}\b",
                0.6,
                Needs::Byte(b":-"),
            ),
            Pattern::new(r"\b[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\b", 0.6, Needs::Byte(b".")),
        ],
        context: &["mac", "mac address", "hardware address", "physical address", "ethernet"],
        check: Check::Invalidate(validate::mac_invalid),
    }
}

pub fn uuid() -> Recognizer {
    Recognizer {
        name: "UuidRecognizer",
        entity: "UUID",
        patterns: vec![Pattern::new(
            r"\b[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}\b",
            0.5,
            Needs::Byte(b"-"),
        )],
        context: &["uuid", "guid", "unique identifier"],
        check: Check::Invalidate(validate::uuid_invalid),
    }
}

pub fn crypto() -> Recognizer {
    Recognizer {
        name: "CryptoRecognizer",
        entity: "CRYPTO",
        patterns: vec![Pattern::new(r"(bc1|[13])[a-zA-HJ-NP-Z0-9]{25,59}", 0.5, Needs::Byte(b"13"))],
        context: &["wallet", "btc", "bitcoin", "crypto"],
        check: Check::Validate(crate::crypto::bitcoin_valid),
    }
}

/// The context words are the old deployment's, which replaced Presidio's.
pub fn credit_card() -> Recognizer {
    Recognizer {
        name: "CreditCardRecognizer",
        entity: "CREDIT_CARD",
        patterns: vec![Pattern::new(
            r"\b(?!1\d{12}(?!\d))((4\d{3})|(5[0-5]\d{2})|(6\d{3})|(1\d{3})|(3\d{3}))[- ]?(\d{3,4})[- ]?(\d{3,4})[- ]?(\d{3,5})\b",
            0.3,
            DIGIT,
        )],
        context: &["credit", "card", "visa", "mastercard", "cc", "amex", "discover"],
        check: Check::Validate(validate::luhn),
    }
}
