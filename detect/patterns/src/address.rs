use crate::recognizer::{Check, Pattern, Prerequisite, Recognizer};

const HOUSE_NUMBER: &str = r"(?<![\w.-])\d{1,6}(?-i:[A-Z])?";
const STREET_NAME_WORD: &str = r"(?-i:[A-Z][A-Za-z'.-]*|\d+(?i:st|nd|rd|th)|de|del|la|las|los|le|van|von|da|di|du)";
const STREET_SUFFIX: &str = r"(?:Street|St|Avenue|Ave|Av|Boulevard|Blvd|Drive|Dr|Lane|Ln|Road|Rd|Way|Terrace|Ter|Circle|Cir|Place|Pl|Parkway|Pkwy|Highway|Hwy|Trail|Trl|Court|Ct|Plaza|Plz|Square|Sq|Loop|Crossing|Xing|Expressway|Expy|Freeway|Fwy|Pike|Alley|Aly|Row)\.?";
const TRAILING_DIRECTION: &str = r"(?:[ \t]+(?-i:N|S|E|W|NE|NW|SE|SW)\b)?";
const UNIT_DESIGNATOR: &str = r"(?:Apartment|Apt|Suite|Ste|Unit|Building|Bldg|Floor|Fl|Room|Rm|Lot|Space|Spc)\.?";
const UNIT_NUMBER: &str = r"[A-Za-z0-9-]{0,5}[A-Za-z0-9]";

pub fn street_address() -> Recognizer {
    let unit = format!(r"(?:,?[ \t]+{UNIT_DESIGNATOR}[ \t]*#?[ \t]*{UNIT_NUMBER}|,?[ \t]*#[ \t]*{UNIT_NUMBER})?");
    let address = format!(r"{HOUSE_NUMBER}(?:[ \t]+{STREET_NAME_WORD}){{1,5}}[ \t]+{STREET_SUFFIX}{TRAILING_DIRECTION}{unit}\b");
    Recognizer {
        name: "StreetAddressRecognizer",
        entity: "LOCATION",
        patterns: vec![Pattern::new(&address, 0.75, Prerequisite::AnyDigit)],
        context_words: &["address", "street", "lives", "ship", "billing", "mailing"],
        check: Check::None,
    }
}
