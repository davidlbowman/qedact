//! The old deployment's own recognizers, from its `recognizers.yaml`.

use crate::recognizer::{Check, Needs, Pattern, Recognizer};

/// Medical record numbers: site-specific, so a prefixed form and a weak one of bare digits.
pub fn mrn() -> Recognizer {
    Recognizer {
        name: "MrnRecognizer",
        entity: "MEDICAL_RECORD_NUMBER",
        patterns: vec![
            Pattern::new(r"\bMRN[-: #]*[A-Z0-9]{5,12}\b", 0.9, Needs::Word(&["mrn"])),
            Pattern::new(r"\b\d{6,10}\b", 0.1, Needs::Digit),
        ],
        context: &["mrn", "medical", "record", "patient", "chart", "pt"],
        check: Check::None,
    }
}

/// US ZIP codes, after a state's abbreviation, which `(?-i:...)` keeps case-sensitive, or alone.
pub fn us_zip() -> Recognizer {
    Recognizer {
        name: "UsZipRecognizer",
        entity: "US_ZIP_CODE",
        patterns: vec![
            Pattern::new(
                r"\b(?-i:A[KLRZ]|C[AOT]|D[CE]|FL|GA|HI|I[ADLN]|K[SY]|LA|M[ADEINOST]|N[CDEHJMVY]|O[HKR]|PA|RI|S[CD]|T[NX]|UT|V[AT]|W[AIVY]),?\s+\d{5}(?:-\d{4})?\b",
                0.7,
                Needs::Digit,
            ),
            Pattern::new(r"\b\d{5}(?:-\d{4})?\b", 0.05, Needs::Digit),
        ],
        context: &["zip", "zipcode", "postal", "postcode", "address"],
        check: Check::None,
    }
}
