use crate::recognizer::{Check, Pattern, Prerequisite, Recognizer};

const GAP_AFTER_LABEL: &str = r"(?:\s*(?:#|no\.?|number|id)\s*:?\s*|\s*:\s*|\s+)";
const ITIN_GROUP_NUMBER: &str = r"(5\d|6[0-5]|7\d|8[0-8]|9([0-2]|[4-9]))";
const MBI_DIGIT: &str = "[0-9]";
const MBI_LETTER: &str = "[ACDEFGHJKMNPQRTUVWXY]";
const MBI_LETTER_OR_DIGIT: &str = "[0-9ACDEFGHJKMNPQRTUVWXY]";

fn after_label(labels: &str, number: &str, score: f64, words: &'static [&'static str]) -> Pattern {
    Pattern::built_in(&format!(r"(?<=\b{labels}{GAP_AFTER_LABEL}){number}"), score, Prerequisite::AnyWord(words))
}

pub fn ssn() -> Recognizer {
    let has_dash = Prerequisite::AnyByte(b"-");
    Recognizer::new(
        "UsSsnRecognizer",
        "US_SSN",
        vec![
            Pattern::built_in(r"\b([0-9]{5})-([0-9]{4})\b", 0.05, has_dash),
            Pattern::built_in(r"\b([0-9]{3})-([0-9]{6})\b", 0.05, has_dash),
            Pattern::built_in(r"\b(([0-9]{3})-([0-9]{2})-([0-9]{4}))\b", 0.05, has_dash),
            Pattern::built_in(r"\b[0-9]{9}\b", 0.05, Prerequisite::AnyDigit),
            Pattern::built_in(r"\b([0-9]{3})[- .]([0-9]{2})[- .]([0-9]{4})\b", 0.5, Prerequisite::AnyDigit),
        ],
        &["social", "security", "ssn", "ssns", "ssid"],
        Check::DropIfInvalid(|text| checksums::is_invalid_ssn(text.as_bytes())),
    )
}

pub fn itin() -> Recognizer {
    let group = ITIN_GROUP_NUMBER;
    Recognizer::unchecked(
        "UsItinRecognizer",
        "US_ITIN",
        vec![
            Pattern::built_in(&format!(r"\b9\d{{2}}[- ]{group}\d{{4}}\b|\b9\d{{2}}{group}[- ]\d{{4}}\b"), 0.05, Prerequisite::AnyDigit),
            Pattern::built_in(&format!(r"\b9\d{{2}}{group}\d{{4}}\b"), 0.3, Prerequisite::AnyDigit),
            Pattern::built_in(&format!(r"\b9\d{{2}}[- ]{group}[- ]\d{{4}}\b"), 0.5, Prerequisite::AnyDigit),
        ],
        &["individual", "taxpayer", "itin", "tax", "payer", "taxid", "tin"],
    )
}

pub fn driver_license() -> Recognizer {
    Recognizer::unchecked(
        "UsLicenseRecognizer",
        "US_DRIVER_LICENSE",
        vec![
            Pattern::built_in(
                r"\b([A-Z][0-9]{3,6}|[A-Z][0-9]{5,9}|[A-Z][0-9]{6,8}|[A-Z][0-9]{4,8}|[A-Z][0-9]{9,11}|[A-Z]{1,2}[0-9]{5,6}|H[0-9]{8}|V[0-9]{6}|X[0-9]{8}|A-Z]{2}[0-9]{2,5}|[A-Z]{2}[0-9]{3,7}|[0-9]{2}[A-Z]{3}[0-9]{5,6}|[A-Z][0-9]{13,14}|[A-Z][0-9]{18}|[A-Z][0-9]{6}R|[A-Z][0-9]{9}|[A-Z][0-9]{1,12}|[0-9]{9}[A-Z]|[A-Z]{2}[0-9]{6}[A-Z]|[0-9]{8}[A-Z]{2}|[0-9]{3}[A-Z]{2}[0-9]{4}|[A-Z][0-9][A-Z][0-9][A-Z]|[0-9]{7,8}[A-Z])\b",
                0.3,
                Prerequisite::AnyDigit,
            ),
            Pattern::built_in(r"\b([0-9]{6,14}|[0-9]{16})\b", 0.01, Prerequisite::AnyDigit),
        ],
        &["driver", "license", "permit", "lic", "identification", "dls", "cdls", "lic#", "driving"],
    )
}

pub fn passport() -> Recognizer {
    Recognizer::unchecked(
        "UsPassportRecognizer",
        "US_PASSPORT",
        vec![
            Pattern::built_in(r"(\b[0-9]{9}\b)", 0.05, Prerequisite::AnyDigit),
            Pattern::built_in(r"(\b[A-Z][0-9]{8}\b)", 0.1, Prerequisite::AnyDigit),
        ],
        &["us", "united", "states", "passport", "passport#", "travel", "document"],
    )
}

pub fn bank_number() -> Recognizer {
    Recognizer::unchecked(
        "UsBankRecognizer",
        "US_BANK_NUMBER",
        vec![Pattern::built_in(r"\b[0-9]{8,17}\b", 0.05, Prerequisite::AnyDigit)],
        &["check", "account", "account#", "acct", "bank", "save", "debit"],
    )
}

pub fn medicare_beneficiary_id() -> Recognizer {
    let (digit, letter, either) = (MBI_DIGIT, MBI_LETTER, MBI_LETTER_OR_DIGIT);
    Recognizer::unchecked(
        "UsMbiRecognizer",
        "US_MBI",
        vec![
            Pattern::built_in(
                &format!(r"\b{digit}{letter}{either}{digit}{letter}{either}{digit}{letter}{letter}{digit}{digit}\b"),
                0.3,
                Prerequisite::AnyDigit,
            ),
            Pattern::built_in(
                &format!(r"\b{digit}{letter}{either}{digit}-{letter}{either}{digit}-{letter}{letter}{digit}{digit}\b"),
                0.5,
                Prerequisite::AnyByte(b"-"),
            ),
        ],
        &["medicare", "mbi", "beneficiary", "cms", "medicaid", "hic", "hicn"],
    )
}

pub fn health_insurance_member_id() -> Recognizer {
    Recognizer::unchecked(
        "UsHealthInsuranceMemberIdRecognizer",
        "US_HEALTH_INSURANCE_MEMBER_ID",
        vec![Pattern::built_in(
            r"\b(?=[A-Z0-9-]{6,20}\b)(?=[A-Z0-9-]*[A-Z])(?=[A-Z0-9-]*\d)[A-Z]{1,5}-?[A-Z0-9]{5,14}\b",
            0.1,
            Prerequisite::AnyDigit,
        )],
        &["member", "subscriber", "insurance", "policy"],
    )
}

pub fn member_id_near_coverage() -> Recognizer {
    Recognizer::unchecked(
        "MemberIdNearCoverageRecognizer",
        "US_HEALTH_INSURANCE_MEMBER_ID",
        vec![Pattern::built_in(r"\b(?-i:[A-Z]{1,4})-?\d{8,11}(?:-\d\d)?\b", 0.1, Prerequisite::AnyDigit)],
        &["coverage", "coverages", "eligibility", "payer", "beneficiary", "copay", "deductible"],
    )
}

pub fn prior_authorization_number() -> Recognizer {
    Recognizer::unchecked(
        "UsPriorAuthorizationNumberRecognizer",
        "US_PRIOR_AUTHORIZATION_NUMBER",
        vec![
            after_label(
                r"(?:prior\s+authorization|prior\s+auth|preauthorization|pre-auth|authorization)",
                r"(?:PA-?)?\d{6,12}\b",
                0.35,
                &["auth"],
            ),
            Pattern::built_in(r"\bPA-?\d{6,12}\b", 0.1, Prerequisite::AnyWord(&["pa"])),
        ],
        &["authorization", "auth", "preauthorization", "approval"],
    )
}

pub fn claim_number() -> Recognizer {
    Recognizer::unchecked(
        "UsClaimNumberRecognizer",
        "US_CLAIM_NUMBER",
        vec![
            after_label(r"(?:claim|medical\s+claim|healthcare\s+claim)", r"(?:CLM-?)?\d{6,15}\b", 0.35, &["claim"]),
            Pattern::built_in(r"\bCLM-?\d{6,15}\b", 0.1, Prerequisite::AnyWord(&["clm"])),
        ],
        &["claim", "billing"],
    )
}

pub fn prescription_number() -> Recognizer {
    let number = r"(?:RX-?)?\d{6,12}\b";
    Recognizer::unchecked(
        "UsPrescriptionNumberRecognizer",
        "US_PRESCRIPTION_NUMBER",
        vec![
            after_label("rx", number, 0.6, &["rx"]),
            after_label("prescription", number, 0.35, &["prescription"]),
            Pattern::built_in(r"\bRX-?\d{6,12}\b", 0.1, Prerequisite::AnyWord(&["rx"])),
        ],
        &["prescription", "pharmacy", "medication"],
    )
}

pub fn referral_number() -> Recognizer {
    Recognizer::unchecked(
        "UsReferralNumberRecognizer",
        "US_REFERRAL_NUMBER",
        vec![
            after_label(r"(?:referral|infusion\s+referral)", r"(?:(?:REF|INF)-?)?\d{6,12}\b", 0.35, &["referral"]),
            Pattern::built_in(r"\b(?:REF|INF)-?\d{6,12}\b", 0.1, Prerequisite::AnyWord(&["ref", "inf"])),
        ],
        &["referral", "infusion", "specialty", "referring"],
    )
}

pub fn medical_license() -> Recognizer {
    Recognizer::new(
        "MedicalLicenseRecognizer",
        "MEDICAL_LICENSE",
        vec![Pattern::built_in(
            r"[abcdefghjklmprstuxABCDEFGHJKLMPRSTUX]{1}[a-zA-Z]{1}\d{7}|[abcdefghjklmprstuxABCDEFGHJKLMPRSTUX]{1}9\d{7}",
            0.4,
            Prerequisite::AnyDigit,
        )],
        &["medical", "certificate", "DEA"],
        Check::ScoreOneIfValid(|text| checksums::is_valid_dea_number(text.as_bytes())),
    )
}
