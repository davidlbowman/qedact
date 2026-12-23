use engine::{Hit, STRICT_DETECTOR};
use findings::SENSITIVE_KEY_DETECTOR;

pub struct Reason {
    pub source: &'static str,
    pub explanation: String,
}

fn readable(entity: &str) -> String {
    let words = match entity {
        "PERSON" => "a person's name",
        "LOCATION" => "a place or address",
        "DATE_TIME" => "a date or time",
        "PHONE_NUMBER" => "a phone number",
        "EMAIL_ADDRESS" => "an email address",
        "IP_ADDRESS" => "an IP address",
        "MEDICAL_RECORD_NUMBER" => "a medical record number",
        "US_SSN" => "a US Social Security number",
        "US_HEALTH_INSURANCE_MEMBER_ID" => "a health plan member id",
        "ID" => "an identifier",
        "SECRET" => "a password, key or token",
        "URL" => "a web address",
        _ => return format!("a value of type {entity}"),
    };
    words.to_string()
}

pub fn reason(hit: &Hit, model_names: &[String]) -> Reason {
    let kind = readable(&hit.entity);
    if model_names.contains(&hit.detector) {
        return Reason { source: "Language model", explanation: format!("The model read the words around it and took it for {kind}.") };
    }
    let (source, explanation) = match hit.detector.as_str() {
        SENSITIVE_KEY_DETECTOR => ("Policy", "The policy redacts everything under this key, whatever it holds.".to_string()),
        STRICT_DETECTOR => ("Strict mode", "Nothing shows that this is safe. Strict mode hides whatever it can't account for.".to_string()),
        "KeyedValueRecognizer" => ("Label", format!("The label in front of it says that it's {kind}.")),
        "CreditCardRecognizer" => ("Pattern", "It has a card number's format, and its check digit is right.".to_string()),
        "IbanRecognizer" => ("Pattern", "It has a bank account number's format, and its check digits are right.".to_string()),
        "CryptoRecognizer" => ("Pattern", "It has a wallet address's format, and its checksum is right.".to_string()),
        "MedicalLicenseRecognizer" => ("Pattern", "It has a medical license number's format, and its check digit is right.".to_string()),
        _ => ("Pattern", format!("It's written the way {kind} is. Telling words nearby raise the score.")),
    };
    Reason { source, explanation }
}
