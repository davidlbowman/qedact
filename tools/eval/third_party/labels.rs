const DETECTED: &[(&str, &[&str])] = &[
    (
        "PERSON",
        &[
            "name", "first_name", "last_name", "user_name", "username", "person", "private_person", "name_male", "name_female", "first_name_male", "first_name_female", "first_name_nonbinary",
            "last_name_male", "last_name_female",
        ],
    ),
    ("DATE_TIME", &["date", "date_of_birth", "private_date"]),
    ("LOCATION", &["address", "street_address", "street_name", "city", "county", "geographic_location", "private_address"]),
    ("US_ZIP_CODE", &["postcode", "zipcode"]),
    ("PHONE_NUMBER", &["phone_number", "fax_number", "private_phone"]),
    ("EMAIL_ADDRESS", &["email", "email_address", "private_email"]),
    ("MEDICAL_RECORD_NUMBER", &["medical_record_number", "medical_id", "other_pii"]),
    ("US_HEALTH_INSURANCE_MEMBER_ID", &["health_plan_beneficiary_number"]),
    ("US_SSN", &["ssn", "social_security_number", "government_id"]),
    ("US_ITIN", &["itin"]),
    ("US_PASSPORT", &["passport"]),
    ("US_DRIVER_LICENSE", &["driver_license"]),
    ("US_BANK_NUMBER", &["account_number", "bank_account"]),
    ("CREDIT_CARD", &["credit_card_number", "credit_debit_card", "credit_card"]),
    ("IBAN_CODE", &["iban", "iban_code"]),
    ("IP_ADDRESS", &["ipv4", "ipv6", "ip_address"]),
    ("MAC_ADDRESS", &["mac_address"]),
    ("URL", &["url", "private_url"]),
    ("SECRET", &["password", "api_key", "auth_token", "private_key", "secret", "login_in_url", "secret_password", "secret_private_key", "secret_token"]),
];

pub const NOT_PERSONAL: &[&str] = &["string", "random_number", "boolean", "color"];

pub fn detected_entity(label: &str) -> Option<&'static str> {
    DETECTED.iter().find(|(_, labels)| labels.contains(&label)).map(|(entity, _)| *entity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_label_is_listed_twice() {
        let mut labels: Vec<&str> = DETECTED.iter().flat_map(|(_, labels)| labels.iter().copied()).chain(NOT_PERSONAL.iter().copied()).collect();
        let listed = labels.len();
        labels.sort();
        labels.dedup();
        assert_eq!(labels.len(), listed);
    }
}
