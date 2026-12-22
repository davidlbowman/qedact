use crate::recognizer::{Check, Pattern, Prerequisite, Recognizer};

pub fn medical_record_number() -> Recognizer {
    Recognizer::new(
        "MrnRecognizer",
        "MEDICAL_RECORD_NUMBER",
        vec![
            Pattern::new(r"\bMRN[-: #]*[A-Z0-9]{5,12}\b", 0.9, Prerequisite::AnyWord(&["mrn"])),
            Pattern::new(r"\b\d{6,10}\b", 0.1, Prerequisite::AnyDigit),
        ],
        &["mrn", "medical", "record", "patient", "chart", "pt"],
        Check::None,
    )
}

pub fn us_zip_code() -> Recognizer {
    Recognizer::new(
        "UsZipRecognizer",
        "US_ZIP_CODE",
        vec![
            Pattern::new(
                r"\b(?-i:A[KLRZ]|C[AOT]|D[CE]|FL|GA|HI|I[ADLN]|K[SY]|LA|M[ADEINOST]|N[CDEHJMVY]|O[HKR]|PA|RI|S[CD]|T[NX]|UT|V[AT]|W[AIVY]),?\s+\d{5}(?:-\d{4})?\b",
                0.7,
                Prerequisite::AnyDigit,
            ),
            Pattern::new(r"\b\d{5}(?:-\d{4})?\b", 0.05, Prerequisite::AnyDigit),
        ],
        &["zip", "zipcode", "postal", "postcode", "address"],
        Check::None,
    )
}
