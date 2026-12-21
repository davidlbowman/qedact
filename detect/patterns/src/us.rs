//! Presidio's US recognizers (`predefined_recognizers/country_specific/us`) that the old
//! deployment enabled, the healthcare ones included.

use crate::recognizer::{Check, Needs, Pattern, Recognizer};
use crate::validate;

const DIGIT: Needs = Needs::Digit;

/// What may sit between a label and its number, in the healthcare recognizers' lookbehinds.
const LABEL_GAP: &str = r"(?:\s*(?:#|no\.?|number|id)\s*:?\s*|\s*:\s*|\s+)";

fn plain(name: &'static str, entity: &'static str, patterns: Vec<Pattern>, context: &'static [&'static str]) -> Recognizer {
    Recognizer { name, entity, patterns, context, check: Check::None }
}

pub fn ssn() -> Recognizer {
    Recognizer {
        name: "UsSsnRecognizer",
        entity: "US_SSN",
        patterns: vec![
            Pattern::new(r"\b([0-9]{5})-([0-9]{4})\b", 0.05, Needs::Byte(b"-")),
            Pattern::new(r"\b([0-9]{3})-([0-9]{6})\b", 0.05, Needs::Byte(b"-")),
            Pattern::new(r"\b(([0-9]{3})-([0-9]{2})-([0-9]{4}))\b", 0.05, Needs::Byte(b"-")),
            Pattern::new(r"\b[0-9]{9}\b", 0.05, DIGIT),
            Pattern::new(r"\b([0-9]{3})[- .]([0-9]{2})[- .]([0-9]{4})\b", 0.5, DIGIT),
        ],
        context: &["social", "security", "ssn", "ssns", "ssid"],
        check: Check::Invalidate(validate::ssn_invalid),
    }
}

pub fn itin() -> Recognizer {
    const MIDDLE: &str = r"(5\d|6[0-5]|7\d|8[0-8]|9([0-2]|[4-9]))";
    plain(
        "UsItinRecognizer",
        "US_ITIN",
        vec![
            Pattern::new(&format!(r"\b9\d{{2}}[- ]{MIDDLE}\d{{4}}\b|\b9\d{{2}}{MIDDLE}[- ]\d{{4}}\b"), 0.05, DIGIT),
            Pattern::new(&format!(r"\b9\d{{2}}{MIDDLE}\d{{4}}\b"), 0.3, DIGIT),
            Pattern::new(&format!(r"\b9\d{{2}}[- ]{MIDDLE}[- ]\d{{4}}\b"), 0.5, DIGIT),
        ],
        &["individual", "taxpayer", "itin", "tax", "payer", "taxid", "tin"],
    )
}

/// Presidio's first pattern has a stray `A-Z]{2}` (a literal `A-Z` and two `]`), kept as it is.
pub fn driver_license() -> Recognizer {
    plain(
        "UsLicenseRecognizer",
        "US_DRIVER_LICENSE",
        vec![
            Pattern::new(
                r"\b([A-Z][0-9]{3,6}|[A-Z][0-9]{5,9}|[A-Z][0-9]{6,8}|[A-Z][0-9]{4,8}|[A-Z][0-9]{9,11}|[A-Z]{1,2}[0-9]{5,6}|H[0-9]{8}|V[0-9]{6}|X[0-9]{8}|A-Z]{2}[0-9]{2,5}|[A-Z]{2}[0-9]{3,7}|[0-9]{2}[A-Z]{3}[0-9]{5,6}|[A-Z][0-9]{13,14}|[A-Z][0-9]{18}|[A-Z][0-9]{6}R|[A-Z][0-9]{9}|[A-Z][0-9]{1,12}|[0-9]{9}[A-Z]|[A-Z]{2}[0-9]{6}[A-Z]|[0-9]{8}[A-Z]{2}|[0-9]{3}[A-Z]{2}[0-9]{4}|[A-Z][0-9][A-Z][0-9][A-Z]|[0-9]{7,8}[A-Z])\b",
                0.3,
                DIGIT,
            ),
            Pattern::new(r"\b([0-9]{6,14}|[0-9]{16})\b", 0.01, DIGIT),
        ],
        &["driver", "license", "permit", "lic", "identification", "dls", "cdls", "lic#", "driving"],
    )
}

pub fn passport() -> Recognizer {
    plain(
        "UsPassportRecognizer",
        "US_PASSPORT",
        vec![
            Pattern::new(r"(\b[0-9]{9}\b)", 0.05, DIGIT),
            Pattern::new(r"(\b[A-Z][0-9]{8}\b)", 0.1, DIGIT),
        ],
        &["us", "united", "states", "passport", "passport#", "travel", "document"],
    )
}

pub fn bank() -> Recognizer {
    plain(
        "UsBankRecognizer",
        "US_BANK_NUMBER",
        vec![Pattern::new(r"\b[0-9]{8,17}\b", 0.05, DIGIT)],
        &["check", "account", "account#", "acct", "bank", "save", "debit"],
    )
}

pub fn mbi() -> Recognizer {
    const N: &str = "[0-9]";
    const A: &str = "[ACDEFGHJKMNPQRTUVWXY]";
    const AN: &str = "[0-9ACDEFGHJKMNPQRTUVWXY]";
    plain(
        "UsMbiRecognizer",
        "US_MBI",
        vec![
            Pattern::new(&format!(r"\b{N}{A}{AN}{N}{A}{AN}{N}{A}{A}{N}{N}\b"), 0.3, DIGIT),
            Pattern::new(&format!(r"\b{N}{A}{AN}{N}-{A}{AN}{N}-{A}{A}{N}{N}\b"), 0.5, Needs::Byte(b"-")),
        ],
        &["medicare", "mbi", "beneficiary", "cms", "medicaid", "hic", "hicn"],
    )
}

pub fn health_insurance_member_id() -> Recognizer {
    plain(
        "UsHealthInsuranceMemberIdRecognizer",
        "US_HEALTH_INSURANCE_MEMBER_ID",
        vec![Pattern::new(
            r"\b(?=[A-Z0-9-]{6,20}\b)(?=[A-Z0-9-]*[A-Z])(?=[A-Z0-9-]*\d)[A-Z]{1,5}-?[A-Z0-9]{5,14}\b",
            0.1,
            DIGIT,
        )],
        &["member", "subscriber", "insurance", "policy"],
    )
}

/// A labelled pattern: a number that a lookbehind finds after one of `labels`.
fn labelled(labels: &str, number: &str, score: f64, words: &'static [&'static str]) -> Pattern {
    Pattern::new(&format!(r"(?<=\b{labels}{LABEL_GAP}){number}"), score, Needs::Word(words))
}

pub fn prior_authorization() -> Recognizer {
    plain(
        "UsPriorAuthorizationNumberRecognizer",
        "US_PRIOR_AUTHORIZATION_NUMBER",
        vec![
            labelled(
                r"(?:prior\s+authorization|prior\s+auth|preauthorization|pre-auth|authorization)",
                r"(?:PA-?)?\d{6,12}\b",
                0.35,
                &["auth"],
            ),
            Pattern::new(r"\bPA-?\d{6,12}\b", 0.1, Needs::Word(&["pa"])),
        ],
        &["authorization", "auth", "preauthorization", "approval"],
    )
}

pub fn claim() -> Recognizer {
    plain(
        "UsClaimNumberRecognizer",
        "US_CLAIM_NUMBER",
        vec![
            labelled(r"(?:claim|medical\s+claim|healthcare\s+claim)", r"(?:CLM-?)?\d{6,15}\b", 0.35, &["claim"]),
            Pattern::new(r"\bCLM-?\d{6,15}\b", 0.1, Needs::Word(&["clm"])),
        ],
        &["claim", "billing"],
    )
}

pub fn prescription() -> Recognizer {
    plain(
        "UsPrescriptionNumberRecognizer",
        "US_PRESCRIPTION_NUMBER",
        vec![
            labelled("rx", r"(?:RX-?)?\d{6,12}\b", 0.6, &["rx"]),
            labelled("prescription", r"(?:RX-?)?\d{6,12}\b", 0.35, &["prescription"]),
            Pattern::new(r"\bRX-?\d{6,12}\b", 0.1, Needs::Word(&["rx"])),
        ],
        &["prescription", "pharmacy", "medication"],
    )
}

pub fn referral() -> Recognizer {
    plain(
        "UsReferralNumberRecognizer",
        "US_REFERRAL_NUMBER",
        vec![
            labelled(r"(?:referral|infusion\s+referral)", r"(?:(?:REF|INF)-?)?\d{6,12}\b", 0.35, &["referral"]),
            Pattern::new(r"\b(?:REF|INF)-?\d{6,12}\b", 0.1, Needs::Word(&["ref", "inf"])),
        ],
        &["referral", "infusion", "specialty", "referring"],
    )
}

pub fn medical_license() -> Recognizer {
    Recognizer {
        name: "MedicalLicenseRecognizer",
        entity: "MEDICAL_LICENSE",
        patterns: vec![Pattern::new(
            r"[abcdefghjklmprstuxABCDEFGHJKLMPRSTUX]{1}[a-zA-Z]{1}\d{7}|[abcdefghjklmprstuxABCDEFGHJKLMPRSTUX]{1}9\d{7}",
            0.4,
            DIGIT,
        )],
        context: &["medical", "certificate", "DEA"],
        check: Check::Validate(validate::dea_valid),
    }
}
