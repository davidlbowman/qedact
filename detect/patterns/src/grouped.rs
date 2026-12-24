use crate::recognizer::{Pattern, Prerequisite, Recognizer};

const BRITISH_AREA_AND_DISTRICT: &str = r"(?-i:[A-PR-UWYZ][A-HK-Y]?\d[A-Z\d]?)";
const BRITISH_UNIT: &str = r"(?-i:\d[ABD-HJLNP-UW-Z]{2})";
const CANADIAN_AREA: &str = r"(?-i:[ABCEGHJ-NPRSTVXY]\d[A-Z])";
const CANADIAN_UNIT: &str = r"(?-i:\d[A-Z]\d)";
const DOTTED_MONTH_AND_DAY: &str = r"\.(?:0?[1-9]|1[0-2])\.(?:0?[1-9]|[12]\d|3[01])(?!\w|\.\d)";
const POSTCODE_WORDS: &[&str] = &["postcode", "postal", "zip", "address"];

pub fn grouped_card_number() -> Recognizer {
    Recognizer::unchecked(
        "GroupedCardNumberRecognizer",
        "CREDIT_CARD",
        vec![
            Pattern::built_in(r"(?<![\w.-])[1-6]\d{3}(?: \d{4}){2} \d{1,4}\b(?![-./:]\d)", 0.5, Prerequisite::AnyDigit),
            Pattern::built_in(r"(?<![\w.-])[1-6]\d{3}(?:-\d{4}){2}-\d{1,4}\b(?![-./:]\d)", 0.5, Prerequisite::AnyByte(b"-")),
            Pattern::built_in(r"(?<![\w.-])3[47]\d{2}[ -]\d{6}[ -]\d{5}\b", 0.5, Prerequisite::AnyDigit),
        ],
        &[],
    )
}

pub fn grouped_bank_account() -> Recognizer {
    let group = |separator: &str| format!(r"(?<![\w-])(?-i:[A-Z]{{2}}\d{{2}}(?:{separator}[A-Z0-9]{{4}}){{2,7}}(?:{separator}[A-Z0-9]{{1,3}})?)(?![\w-])");
    Recognizer::unchecked(
        "GroupedBankAccountRecognizer",
        "IBAN_CODE",
        vec![Pattern::built_in(&group(" "), 0.5, Prerequisite::AnyDigit), Pattern::built_in(&group("-"), 0.5, Prerequisite::AnyByte(b"-"))],
        &[],
    )
}

pub fn british_national_insurance_number() -> Recognizer {
    Recognizer::unchecked(
        "UkNationalInsuranceNumberRecognizer",
        "UK_NINO",
        vec![Pattern::built_in(r"\b(?-i:[A-Z]{2}) ?\d{2} ?\d{2} ?\d{2} ?(?-i:[A-DFMPT])\b", 0.5, Prerequisite::AnyDigit)],
        &["national insurance", "nino", "ni"],
    )
}

pub fn canadian_social_insurance_number() -> Recognizer {
    Recognizer::unchecked(
        "CanadianSocialInsuranceNumberRecognizer",
        "CA_SIN",
        vec![Pattern::built_in(r"(?<![\w+.-])\d{3}([ -])\d{3}[ -]\d{3}\b(?![ .-]?\d)", 0.05, Prerequisite::AnyDigit)],
        &["ssn", "ssns", "social", "insurance", "sin"],
    )
}

pub fn british_postcode() -> Recognizer {
    Recognizer::unchecked(
        "UkPostcodeRecognizer",
        "POSTCODE",
        vec![
            Pattern::built_in(&format!(r"\b{BRITISH_AREA_AND_DISTRICT} {BRITISH_UNIT}\b"), 0.5, Prerequisite::AnyDigit),
            Pattern::built_in(&format!(r"\b{BRITISH_AREA_AND_DISTRICT}{BRITISH_UNIT}\b"), 0.05, Prerequisite::AnyDigit),
        ],
        POSTCODE_WORDS,
    )
}

pub fn canadian_postal_code() -> Recognizer {
    Recognizer::unchecked(
        "CanadianPostalCodeRecognizer",
        "POSTCODE",
        vec![
            Pattern::built_in(&format!(r"\b{CANADIAN_AREA} {CANADIAN_UNIT}\b"), 0.5, Prerequisite::AnyDigit),
            Pattern::built_in(&format!(r"\b{CANADIAN_AREA}{CANADIAN_UNIT}\b"), 0.05, Prerequisite::AnyDigit),
        ],
        POSTCODE_WORDS,
    )
}

pub fn hyphenated_plan_number() -> Recognizer {
    Recognizer::unchecked(
        "HyphenatedPlanNumberRecognizer",
        "US_HEALTH_INSURANCE_MEMBER_ID",
        vec![Pattern::built_in(r"(?<![\w-])(?=[A-Z0-9-]*\d)(?=[A-Z0-9-]*[A-Z])(?-i:[A-Z0-9]{3,5}-[A-Z0-9]{3}-[A-Z0-9]{4})(?![\w-])", 0.1, Prerequisite::AnyByte(b"-"))],
        &["beneficiary", "member", "subscriber", "insurance", "policy", "medicare", "medicaid", "plan"],
    )
}

pub fn dotted_date_starting_with_the_year() -> Recognizer {
    Recognizer::unchecked(
        "DottedYearFirstDateRecognizer",
        "DATE_TIME",
        vec![
            Pattern::built_in(&format!(r"(?<![\w.])(?:19\d\d|200\d|201[0-5]){DOTTED_MONTH_AND_DAY}"), 0.6, Prerequisite::AnyByte(b".")),
            Pattern::built_in(&format!(r"(?<![\w.])20\d\d{DOTTED_MONTH_AND_DAY}"), 0.1, Prerequisite::AnyByte(b".")),
        ],
        &["date", "birth", "dob", "born", "issued", "expir"],
    )
}

pub fn labelled_postcode() -> Recognizer {
    Recognizer::unchecked(
        "LabelledPostcodeRecognizer",
        "POSTCODE",
        vec![Pattern::built_in(
            r"(?<=\b(?:post[ _-]{0,2}code|postal[ _-]{0,2}code|pin[ _]?code|zip[ _]?code|zip)(?:\*\*:|:\*\*|:) ?)(?:\d{4,6}|[A-Z]{1,2}\d[A-Z0-9]?[ -]?[A-Z0-9]{3,4})\b(?!-?\d)",
            0.6,
            Prerequisite::AnyDigit,
        )],
        &[],
    )
}

pub fn spaced_mac_address() -> Recognizer {
    Recognizer::unchecked(
        "SpacedMacAddressRecognizer",
        "MAC_ADDRESS",
        vec![Pattern::built_in(r"(?<![\w:-]|[0-9a-f]{2} )[0-9a-f]{2}(?: [0-9a-f]{2}){5}\b(?! [0-9a-f]{2}\b)", 0.1, Prerequisite::AnyWord(&["mac"]))],
        &["mac"],
    )
}

pub fn phone_number_with_extension() -> Recognizer {
    Recognizer::unchecked(
        "PhoneNumberWithExtensionRecognizer",
        "PHONE_NUMBER",
        vec![
            Pattern::built_in(r"(?<![\w.+-])(?:\+?1[-. ]|001-)?(?:\(\d{3}\) ?|\d{3}[-.])\d{3}[-.]\d{4}x\d{2,5}\b", 0.6, Prerequisite::AnyWord(&["x"])),
            Pattern::built_in(r"\+\d{1,3} ?\(0\) ?\d{8,10}\b", 0.6, Prerequisite::AnyByte(b"+")),
        ],
        &[],
    )
}
