use crate::recognizer::{Check, Pattern, Prerequisite, Recognizer};

pub fn medical_record_number() -> Recognizer {
    Recognizer {
        name: "MrnRecognizer",
        entity: "MEDICAL_RECORD_NUMBER",
        patterns: vec![
            Pattern::new(r"\bMRN[-: #]*[A-Z0-9]{5,12}\b", 0.9, Prerequisite::AnyWord(&["mrn"])),
            Pattern::new(r"\b\d{6,10}\b", 0.1, Prerequisite::AnyDigit),
        ],
        context_words: &["mrn", "medical", "record", "patient", "chart", "pt"],
        check: Check::None,
    }
}

pub fn us_zip_code() -> Recognizer {
    Recognizer {
        name: "UsZipRecognizer",
        entity: "US_ZIP_CODE",
        patterns: vec![
            Pattern::new(
                r"\b(?-i:A[KLRZ]|C[AOT]|D[CE]|FL|GA|HI|I[ADLN]|K[SY]|LA|M[ADEINOST]|N[CDEHJMVY]|O[HKR]|PA|RI|S[CD]|T[NX]|UT|V[AT]|W[AIVY]),?\s+\d{5}(?:-\d{4})?\b",
                0.7,
                Prerequisite::AnyDigit,
            ),
            Pattern::new(r"\b\d{5}(?:-\d{4})?\b", 0.05, Prerequisite::AnyDigit),
        ],
        context_words: &["zip", "zipcode", "postal", "postcode", "address"],
        check: Check::None,
    }
}
