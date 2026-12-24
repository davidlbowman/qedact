use crate::recognizer::{Check, Pattern, Prerequisite, Recognizer};
use crate::{bitcoin, ip_address};

const IPV4_OCTET: &str = r"(?:25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)";
const IPV6_PREFIX_LENGTH: &str = r"(?:/(?:12[0-8]|1[01]\d|[1-9]?\d))?";
const HEXTET: &str = "[0-9A-Fa-f]{1,4}";
const MONTH_NUMBER: &str = "([1-9]|0[1-9]|1[0-2])";
const DAY_NUMBER: &str = "([1-9]|0[1-9]|[1-2][0-9]|3[0-1])";
const MONTH_ABBREVIATION: &str = "(JAN|FEB|MAR|APR|MAY|JUN|JUL|AUG|SEP|OCT|NOV|DEC)";
const TWO_OR_FOUR_DIGIT_YEAR: &str = r"(\d{4}|\d{2})";
const ISO_DATE: &str = r"\d{4}-(?:0[1-9]|1[0-2])-(?:0[1-9]|[12]\d|3[01])";
const ISO_ZONE: &str = r"([+-][0-2]\d:[0-5]\d|Z)";
const EMAIL_LOCAL_CHAR: &str = r"[!#$%&'*+\-/=?^_`{|}~\w]";

pub fn email_address() -> Recognizer {
    let local_part = format!(r"(({EMAIL_LOCAL_CHAR})|({EMAIL_LOCAL_CHAR}[!#$%&'*+\-/=?^_`{{|}}~\.\w]{{0,}}{EMAIL_LOCAL_CHAR}))");
    Recognizer::new(
        "EmailRecognizer",
        "EMAIL_ADDRESS",
        vec![Pattern::built_in(
            &format!(r"\b({local_part}[@]\w+(?:-+\w+)*(?:\.\w+(?:-+\w+)*)+)\b"),
            0.5,
            Prerequisite::AnyByte(b"@"),
        )],
        &["email"],
        Check::ScoreOneIfRegisteredDomain,
    )
}

fn dotted_ipv4() -> String {
    format!(r"(?:{IPV4_OCTET}\.){{3}}{IPV4_OCTET}")
}

pub fn ip_address() -> Recognizer {
    let ipv4 = dotted_ipv4();
    let has_colon = Prerequisite::AnyByte(b":");
    let full_or_compressed_ipv6 = [
        format!("(?:{HEXTET}:){{7}}{HEXTET}"),
        format!("(?:{HEXTET}:){{1,7}}:"),
        format!(":(?::{HEXTET}){{1,7}}"),
        format!("(?:{HEXTET}:){{1,6}}:{HEXTET}"),
        format!("(?:{HEXTET}:){{1,5}}(?::{HEXTET}){{1,2}}"),
        format!("(?:{HEXTET}:){{1,4}}(?::{HEXTET}){{1,3}}"),
        format!("(?:{HEXTET}:){{1,3}}(?::{HEXTET}){{1,4}}"),
        format!("(?:{HEXTET}:){{1,2}}(?::{HEXTET}){{1,5}}"),
        format!("{HEXTET}:(?::{HEXTET}){{1,6}}"),
        format!(":(?::{HEXTET}){{1,6}}"),
    ]
    .join("|");
    Recognizer::new(
        "IpRecognizer",
        "IP_ADDRESS",
        vec![
            Pattern::built_in(&format!(r"(?<![\w:])::(?:ffff(?::0{{1,4}})?:)?{ipv4}{IPV6_PREFIX_LENGTH}\b"), 0.6, has_colon),
            Pattern::built_in(
                &format!(r"(?<![\w:])(?:(?:{HEXTET}:){{1,5}}:(?:{HEXTET}:){{0,4}}|(?:{HEXTET}:){{6}}){ipv4}{IPV6_PREFIX_LENGTH}\b"),
                0.6,
                has_colon,
            ),
            Pattern::built_in(
                &format!(r"\b{IPV4_OCTET}\.{IPV4_OCTET}\.{IPV4_OCTET}\.{IPV4_OCTET}(?:/(?:[0-2]?\d|3[0-2]))?\b"),
                0.6,
                Prerequisite::AnyByte(b"."),
            ),
            Pattern::built_in(
                &format!(r"(?<![\w:])(?:{full_or_compressed_ipv6})(?:%[0-9a-zA-Z]+)?{IPV6_PREFIX_LENGTH}(?![\w:]|\.\d)"),
                0.6,
                has_colon,
            ),
            Pattern::built_in(&format!(r"(?<![\w:])::{IPV6_PREFIX_LENGTH}(?![\w:])"), 0.1, has_colon),
        ],
        &["ip", "ipv4", "ipv6"],
        Check::DropIfInvalid(ip_address::is_invalid),
    )
}

pub fn url() -> Recognizer {
    let host_and_path = include_str!("url_base.txt");
    let mentions_http = Prerequisite::AnyWord(&["http"]);
    Recognizer::unchecked(
        "UrlRecognizer",
        "URL",
        vec![
            Pattern::built_in(&format!("(?i)(?:https?://){host_and_path}"), 0.6, mentions_http),
            Pattern::built_in(&format!("(?i){host_and_path}"), 0.5, Prerequisite::AnyByte(b".")),
            Pattern::built_in(&format!(r#"(?i)["'](https?://{host_and_path})["']"#), 0.6, mentions_http),
            Pattern::built_in(&format!(r#"(?i)["']({host_and_path})["']"#), 0.5, Prerequisite::AnyByte(b"\"'")),
        ],
        &["url", "website", "link"],
    )
}

pub fn url_with_scheme() -> Recognizer {
    let internal_host = r"(?:[a-z0-9-]+\.)*(?:local|localhost|internal|svc|lan|test|invalid|intranet|corp|localdomain)[:/]";
    let ipv4 = dotted_ipv4();
    let host = format!(r"(?:{ipv4}|(?:[a-z0-9-]+\.)+[a-z]{{2,24}})");
    let path = r#"(?:/[^\s()<>"'`|*\\]*)?"#;
    Recognizer::unchecked(
        "UrlWithSchemeRecognizer",
        "URL",
        vec![
            Pattern::built_in(&format!(r"\bhttps?://(?!{internal_host}){host}(?::\d{{1,5}})?{path}"), 0.6, Prerequisite::AnyWord(&["http"])),
            Pattern::built_in(&format!(r"\bs?ftps?://(?!{internal_host}){host}(?::\d{{1,5}})?{path}"), 0.6, Prerequisite::AnyWord(&["ftp"])),
        ],
        &[],
    )
}

pub fn date_time() -> Recognizer {
    let iso_time = r"T[0-2]\d:[0-5]\d";
    let iso_seconds = r":[0-5]\d";
    let date = |pattern: String, score: f64| Pattern::built_in(&format!(r"\b({pattern})\b"), score, Prerequisite::AnyDigit);
    let patterns = vec![
        Pattern::built_in(
            &format!(
                r"\b(?:({ISO_DATE}{iso_time}{iso_seconds}\.\d+{ISO_ZONE})|({ISO_DATE}{iso_time}{iso_seconds}{ISO_ZONE})|({ISO_DATE}{iso_time}{ISO_ZONE}))\b"
            ),
            0.8,
            Prerequisite::AnyDigit,
        ),
        date(format!("{MONTH_NUMBER}/{DAY_NUMBER}/{TWO_OR_FOUR_DIGIT_YEAR}"), 0.6),
        date(format!("{DAY_NUMBER}/{MONTH_NUMBER}/{TWO_OR_FOUR_DIGIT_YEAR}"), 0.6),
        date(format!(r"\d{{4}}/{MONTH_NUMBER}/{DAY_NUMBER}"), 0.6),
        date(format!(r"{MONTH_NUMBER}-{DAY_NUMBER}-\d{{4}}"), 0.6),
        date(format!(r"{DAY_NUMBER}-{MONTH_NUMBER}-\d{{4}}"), 0.6),
        date(format!(r"\d{{4}}-{MONTH_NUMBER}-{DAY_NUMBER}"), 0.6),
        date(format!(r"{DAY_NUMBER}\.{MONTH_NUMBER}\.{TWO_OR_FOUR_DIGIT_YEAR}"), 0.6),
        date(format!(r"\d{{4}}\.{MONTH_NUMBER}\.{DAY_NUMBER}{iso_time}(?:{iso_seconds})?{ISO_ZONE}?"), 0.6),
        date(format!("{DAY_NUMBER}-{MONTH_ABBREVIATION}-{TWO_OR_FOUR_DIGIT_YEAR}"), 0.6),
        date(format!("{MONTH_ABBREVIATION}-{TWO_OR_FOUR_DIGIT_YEAR}"), 0.6),
        date(format!("{DAY_NUMBER}-{MONTH_ABBREVIATION}"), 0.6),
        date(format!(r"{MONTH_NUMBER}/\d{{4}}"), 0.2),
        date(format!(r"{MONTH_NUMBER}/\d{{2}}"), 0.1),
    ];
    Recognizer::unchecked(
        "DateRecognizer",
        "DATE_TIME",
        patterns,
        &["date", "birthday"],
    )
}

pub fn mac_address() -> Recognizer {
    let hex_pair = "[0-9A-Fa-f]{2}";
    let hex_quad = "[0-9A-Fa-f]{4}";
    Recognizer::new(
        "MacAddressRecognizer",
        "MAC_ADDRESS",
        vec![
            Pattern::built_in(
                &format!(r"\b(?:{hex_pair}:(?:{hex_pair}:){{4}}|{hex_pair}-(?:{hex_pair}-){{4}}){hex_pair}\b"),
                0.6,
                Prerequisite::AnyByte(b":-"),
            ),
            Pattern::built_in(&format!(r"\b{hex_quad}\.{hex_quad}\.{hex_quad}\b"), 0.6, Prerequisite::AnyByte(b".")),
        ],
        &["mac", "mac address", "hardware address", "physical address", "ethernet"],
        Check::DropIfInvalid(|text| checksums::is_invalid_mac_address(text.as_bytes())),
    )
}

pub fn uuid() -> Recognizer {
    Recognizer::new(
        "UuidRecognizer",
        "UUID",
        vec![Pattern::built_in(
            r"\b[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}\b",
            0.5,
            Prerequisite::AnyByte(b"-"),
        )],
        &["uuid", "guid", "unique identifier"],
        Check::DropIfInvalid(|text| checksums::is_invalid_uuid(text.as_bytes())),
    )
}

pub fn crypto_wallet() -> Recognizer {
    Recognizer::new(
        "CryptoRecognizer",
        "CRYPTO",
        vec![Pattern::built_in(r"(bc1|[13])[a-zA-HJ-NP-Z0-9]{25,59}", 0.5, Prerequisite::AnyByte(b"13"))],
        &["wallet", "btc", "bitcoin", "crypto"],
        Check::ScoreOneIfValid(bitcoin::is_valid_address),
    )
}

pub fn credit_card() -> Recognizer {
    Recognizer::new(
        "CreditCardRecognizer",
        "CREDIT_CARD",
        vec![Pattern::built_in(
            r"\b(?!1\d{12}(?!\d))((4\d{3})|(5[0-5]\d{2})|(6\d{3})|(1\d{3})|(3\d{3}))[- ]?(\d{3,4})[- ]?(\d{3,4})[- ]?(\d{3,5})\b",
            0.3,
            Prerequisite::AnyDigit,
        )],
        &["credit", "card", "visa", "mastercard", "cc", "amex", "discover"],
        Check::ScoreOneIfValid(|text| checksums::passes_luhn(text.as_bytes())),
    )
}
