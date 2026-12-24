use crate::recognizer::{Pattern, Prerequisite, Recognizer};

pub fn medical_record_number() -> Recognizer {
    Recognizer::unchecked(
        "MrnRecognizer",
        "MEDICAL_RECORD_NUMBER",
        vec![
            Pattern::built_in(r"\bMRN[-: #]*[A-Z0-9]{5,12}\b", 0.9, Prerequisite::AnyWord(&["mrn"])),
            Pattern::built_in(r"\b\d{6,10}\b", 0.1, Prerequisite::AnyDigit),
        ],
        &["mrn", "medical", "record", "patient", "chart", "pt"],
    )
}

pub fn lettered_or_hyphenated_record_number() -> Recognizer {
    Recognizer::unchecked(
        "RecordNumberRecognizer",
        "MEDICAL_RECORD_NUMBER",
        vec![
            Pattern::built_in(r"\b(?-i:[A-Z]{1,3})-?\d{6,10}\b", 0.1, Prerequisite::AnyDigit),
            Pattern::built_in(r"\b(?!(?:19|20)\d\d-(?:19|20)\d\d\b)(?:(?-i:[A-Z])\d{2,3}|\d{3,4})-\d{4,6}\b(?!-\d)", 0.1, Prerequisite::AnyDigit),
        ],
        &["mrn", "patient", "record", "chart"],
    )
}

pub fn us_zip_code() -> Recognizer {
    Recognizer::unchecked(
        "UsZipRecognizer",
        "US_ZIP_CODE",
        vec![
            Pattern::built_in(
                r"\b(?-i:A[KLRZ]|C[AOT]|D[CE]|FL|GA|HI|I[ADLN]|K[SY]|LA|M[ADEINOST]|N[CDEHJMVY]|O[HKR]|PA|RI|S[CD]|T[NX]|UT|V[AT]|W[AIVY]),?\s+\d{5}(?:-\d{4})?\b",
                0.7,
                Prerequisite::AnyDigit,
            ),
            Pattern::built_in(r"\b\d{5}(?:-\d{4})?\b", 0.05, Prerequisite::AnyDigit),
        ],
        &["zip", "zipcode", "postal", "postcode", "address"],
    )
}
