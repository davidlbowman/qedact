use crate::recognizer::{Pattern, Prerequisite, Recognizer};

const HOUSE_NUMBER: &str = r"(?<![\w.-])\d{1,6}(?-i:[A-Z])?";
const STREET_NAME_WORD: &str = r"(?-i:[A-Z][A-Za-z'.-]*|\d+(?i:st|nd|rd|th)|de|del|la|las|los|le|van|von|da|di|du)";
const STREET_SUFFIX: &str = r"(?:Street|St|Avenue|Ave|Av|Boulevard|Blvd|Drive|Dr|Lane|Ln|Road|Rd|Way|Terrace|Ter|Circle|Cir|Place|Pl|Parkway|Pkwy|Highway|Hwy|Trail|Trl|Court|Ct|Plaza|Plz|Square|Sq|Loop|Crossing|Xing|Expressway|Expy|Freeway|Fwy|Pike|Alley|Aly|Row)\.?";
const LESS_COMMON_STREET_SUFFIX: &str = r"(?:Access|Alleyway|Anex|Annex|Arcade|Bayou|Beach|Bend|Block|Bluffs?|Bottom|Branch|Bridge|Brooks?|Burgs?|Bypass|Camp|Canyon|Cape|Causeway|Centers?|Chase|Circles|Cliffs?|Close|Club|Common|Corners?|Course|Courts|Coves?|Creek|Crescent|Crest|Crossroad|Curve|Dale|Dam|Divide|Drives|Estates?|Expressway|Extensions?|Falls|Ferry|Fields?|Flats?|Fords?|Forest|Forges?|Forks?|Fort|Ganj|Gardens?|Gateway|Glens?|Greens?|Groves?|Harbors?|Haven|Heights|Highroad|Hills?|Hollow|Inlet|Islands?|Isle|Junctions?|Keys?|Knolls?|Lakes?|Landing|Light|Lights|Loaf|Locks?|Lodge|Mall|Manors?|Marg|Meadows?|Mews|Mills?|Mission|Motorway|Mount|Mountains?|Nagar|Neck|Orchard|Oval|Overpass|Park|Parks|Parkways|Pass|Passage|Path|Pines?|Plains?|Points?|Ports?|Prairie|Radial|Ramp|Ranch|Rapids?|Rest|Ridges?|River|Roads|Route|Run|Shoals?|Shores?|Skyway|Springs?|Spurs?|Squares|Station|Stravenue|Stream|Streets|Summit|Throughway|Tor|Trace|Track|Trafficway|Trailer|Tunnel|Turnpike|Underpass|Unions?|Valleys?|Viaduct|Views?|Villages?|Villas?|Ville|Vista|Walks?|Wall|Wells?|Zila|Chowk)";
const STREET_WORD_BEFORE_THE_NAME: &str = r"(?:Via|Viale|Corso|Piazza|Piazzale|Rua|Rue|Avenida|Travessa|Calle|Carrer|Carrera|Paseo|Camino|Ulitsa|Ulica|Ul\.|Ulice|Jalan|Jl\.|Strada|Straat|Strasse|Straße|Prospekt)";
const TRAILING_DIRECTION: &str = r"(?:[ \t]+(?-i:N|S|E|W|NE|NW|SE|SW)\b)?";
const UNIT_DESIGNATOR: &str = r"(?:Apartment|Apt|Suite|Ste|Unit|Building|Bldg|Floor|Fl|Room|Rm|Lot|Space|Spc)\.?";
const UNIT_NUMBER: &str = r"[A-Za-z0-9-]{0,5}[A-Za-z0-9]";

const US_STATE_NAMES: &str = "Alabama|Alaska|Arizona|Arkansas|California|Colorado|Connecticut|Delaware|District of Columbia|Florida|Georgia|Hawaii|Idaho|Illinois|Indiana|Iowa|Kansas|Kentucky|Louisiana|Maine|Maryland|Massachusetts|Michigan|Minnesota|Mississippi|Missouri|Montana|Nebraska|Nevada|New Hampshire|New Jersey|New Mexico|New York|North Carolina|North Dakota|Ohio|Oklahoma|Oregon|Pennsylvania|Rhode Island|South Carolina|South Dakota|Tennessee|Texas|Utah|Vermont|Virginia|Washington|West Virginia|Wisconsin|Wyoming";

pub fn zip_code_after_state_name() -> Recognizer {
    Recognizer::unchecked(
        "UsZipAfterStateNameRecognizer",
        "US_ZIP_CODE",
        vec![Pattern::built_in(&format!(r"(?<=\b(?:{US_STATE_NAMES}),?[ \t]+)\d{{5}}(?:-\d{{4}})?\b"), 0.7, Prerequisite::AnyDigit)],
        &[],
    )
}

pub fn street_address() -> Recognizer {
    let unit = format!(r"(?:,?[ \t]+{UNIT_DESIGNATOR}[ \t]*#?[ \t]*{UNIT_NUMBER}|,?[ \t]*#[ \t]*{UNIT_NUMBER})?");
    let address = format!(r"(?:(?<![\w.-])\d{{1,5}} )?{HOUSE_NUMBER}(?:[ \t]+{STREET_NAME_WORD}){{1,5}}[ \t]+{STREET_SUFFIX}{TRAILING_DIRECTION}{unit}\b");
    let any_house_number = r"(?<![\w.-])(?:H\.? ?No\.? ?)?\d{1,5}(?-i:[A-Z])?(?:/\d{1,5}| \d{1,5})?";
    let name = r"(?-i:[A-Z][A-Za-z'-]+)";
    let with_less_common_suffix = format!(r"{any_house_number} {name}(?: {name})?[ \t]+{LESS_COMMON_STREET_SUFFIX}{unit}\b");
    let with_street_word_first = format!(r"(?-i:\b{STREET_WORD_BEFORE_THE_NAME}(?: (?:de|del|della|dei|das|dos|da|do|di|la|las|los|el))*(?: [A-ZÀ-Þ][A-Za-zÀ-ÿ'-]+){{1,3}}),? (?:No\.? ?|n[ºo°]\.? ?)?\d{{1,4}}[A-Za-z]?\b");
    let with_german_ending = r"\b(?-i:[A-ZÀ-Þ][A-Za-zÀ-ÿ-]*(?:straße|strasse|straat|gasse|gatan|gata|vägen|veien|laan|gracht)) \d{1,4}[a-z]?\b";
    Recognizer::unchecked(
        "StreetAddressRecognizer",
        "LOCATION",
        vec![
            Pattern::built_in(&address, 0.75, Prerequisite::AnyDigit),
            Pattern::built_in(&with_less_common_suffix, 0.6, Prerequisite::AnyDigit),
            Pattern::built_in(&with_street_word_first, 0.6, Prerequisite::AnyDigit),
            Pattern::built_in(with_german_ending, 0.6, Prerequisite::AnyDigit),
        ],
        &["address", "street", "lives", "ship", "billing", "mailing"],
    )
}

pub fn labelled_address() -> Recognizer {
    let label = r"(?:address|ship to|bill to|deliver to|location|sender|receiver|shipper|consignee|recipient)";
    let first_line = r#"(?:H\. ?No\. ?|No\. ?|Flat )?\d[^\n,*|;:<>="{}]{3,50}"#;
    let next_line = r#"(?:, ?(?=[A-Z0-9])(?![^,\n:]{0,30}:)[^\n,*|;:<>="{}.]{2,40}){0,5}"#;
    Recognizer::unchecked(
        "LabelledAddressRecognizer",
        "LOCATION",
        vec![Pattern::built_in(&format!(r"(?<=\b{label}(?:\*\*:|:\*\*|:)[ \n]{{0,2}})(?=\d{{1,6}}[A-Z]?[ ,/]|H\. ?No|No\.|Flat ){first_line}{next_line}"), 0.6, Prerequisite::AnyByte(b":"))],
        &[],
    )
}

pub fn military_address() -> Recognizer {
    Recognizer::unchecked(
        "MilitaryAddressRecognizer",
        "LOCATION",
        vec![Pattern::built_in(
            r"\b(?-i:(?:(?:PSC|Unit|UNIT|USNS|USS|USNV|USCGC) [A-Za-z0-9]+,?(?: Box \d{1,5})?,?\s{1,3})?(?:APO|FPO|DPO),? A[AEP]) \d{5}(?:-\d{4})?\b",
            0.75,
            Prerequisite::AnyWord(&["apo", "fpo", "dpo"]),
        )],
        &[],
    )
}

pub fn county() -> Recognizer {
    let not_a_name = r"(?!(?:The|This|That|Your|Our|Any|Each|Every|All|Which|State|City|Per|By|In|And|Or)\b)";
    Recognizer::unchecked(
        "CountyRecognizer",
        "LOCATION",
        vec![Pattern::built_in(
            &format!(r"\b(?-i:{not_a_name}[A-Z][a-z]+(?:[ -]{not_a_name}[A-Z][a-z]+)? (?:County|Parish)|(?:County|COUNTY) (?:of|OF) [A-Z][A-Za-z]+)\b"),
            0.6,
            Prerequisite::AnyWord(&["county", "parish"]),
        )],
        &[],
    )
}
