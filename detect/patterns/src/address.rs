use crate::recognizer::{Check, Pattern, Prerequisite, Recognizer};

const HOUSE_NUMBER: &str = r"(?<![\w.-])\d{1,6}(?-i:[A-Z])?";
const STREET_NAME_WORD: &str = r"(?-i:[A-Z][A-Za-z'.-]*|\d+(?i:st|nd|rd|th)|de|del|la|las|los|le|van|von|da|di|du)";
const STREET_SUFFIX: &str = r"(?:Street|St|Avenue|Ave|Av|Boulevard|Blvd|Drive|Dr|Lane|Ln|Road|Rd|Way|Terrace|Ter|Circle|Cir|Place|Pl|Parkway|Pkwy|Highway|Hwy|Trail|Trl|Court|Ct|Plaza|Plz|Square|Sq|Loop|Crossing|Xing|Expressway|Expy|Freeway|Fwy|Pike|Alley|Aly|Row)\.?";
const TRAILING_DIRECTION: &str = r"(?:[ \t]+(?-i:N|S|E|W|NE|NW|SE|SW)\b)?";
const UNIT_DESIGNATOR: &str = r"(?:Apartment|Apt|Suite|Ste|Unit|Building|Bldg|Floor|Fl|Room|Rm|Lot|Space|Spc)\.?";
const UNIT_NUMBER: &str = r"[A-Za-z0-9-]{0,5}[A-Za-z0-9]";

const US_STATE_NAMES: &str = "Alabama|Alaska|Arizona|Arkansas|California|Colorado|Connecticut|Delaware|District of Columbia|Florida|Georgia|Hawaii|Idaho|Illinois|Indiana|Iowa|Kansas|Kentucky|Louisiana|Maine|Maryland|Massachusetts|Michigan|Minnesota|Mississippi|Missouri|Montana|Nebraska|Nevada|New Hampshire|New Jersey|New Mexico|New York|North Carolina|North Dakota|Ohio|Oklahoma|Oregon|Pennsylvania|Rhode Island|South Carolina|South Dakota|Tennessee|Texas|Utah|Vermont|Virginia|Washington|West Virginia|Wisconsin|Wyoming";

pub fn zip_code_after_state_name() -> Recognizer {
    Recognizer {
        name: "UsZipAfterStateNameRecognizer",
        entity: "US_ZIP_CODE",
        patterns: vec![Pattern::new(&format!(r"(?<=\b(?:{US_STATE_NAMES}),?[ \t]+)\d{{5}}(?:-\d{{4}})?\b"), 0.7, Prerequisite::AnyDigit)],
        context_words: &[],
        check: Check::None,
    }
}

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
