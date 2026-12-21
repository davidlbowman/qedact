//! Lines checked against Presidio itself (the analyzer the old deployment ran, with its YAML),
//! each with every hit it gave: span, entity and score after context.

use super::*;

/// Each line and Presidio's hits, sorted by span, entity and score.
const PRESIDIO: &[(&str, &[(&str, &str, f64)])] = &[
    ("card 4111 1111 1111 1111 exp 12/27", &[("4111 1111 1111 1111", "CREDIT_CARD", 1.0), ("12/27", "DATE_TIME", 0.1)]),
    ("amex 378282246310005", &[("378282246310005", "CREDIT_CARD", 1.0), ("378282246310005", "US_BANK_NUMBER", 0.05)]),
    ("visa 4111111111111112", &[("4111111111111112", "US_BANK_NUMBER", 0.05), ("4111111111111112", "US_DRIVER_LICENSE", 0.01)]),
    ("btc:15ZoY9uTWa3hhUyCpadgbh2abKsQqZQaRG", &[("15ZoY9uTWa3hhUyCpadgbh2abKsQqZQaRG", "CRYPTO", 1.0)]),
    ("wallet bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq", &[("bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq", "CRYPTO", 1.0)]),
    ("jane.doe@example.com", &[("jane.do", "URL", 0.5), ("jane.doe@example.com", "EMAIL_ADDRESS", 1.0), ("example.com", "URL", 0.5)]),
    ("EMAIL JANE.DOE@TEST.INVALID", &[("JANE.DO", "URL", 0.5), ("TEST.IN", "URL", 0.5)]),
    ("j.smith@sub.example.museum,", &[("j.sm", "URL", 0.5), ("j.smith@sub.example.museum", "EMAIL_ADDRESS", 1.0), ("sub.example.mu", "URL", 0.5)]),
    ("contact a.b.c@example.xn--p1ai", &[("a.b.c@example.xn--p1ai", "EMAIL_ADDRESS", 1.0)]),
    ("iban DE89 3704 0044 0532 0130 00", &[("DE89 3704 0044 0532 0130 00", "IBAN_CODE", 1.0)]),
    ("GB82 WEST 1234 5698 7654 32", &[("GB82 WEST 1234 5698 7654 32", "IBAN_CODE", 1.0)]),
    ("gb82west12345698765432", &[("gb82west12345698765432", "IBAN_CODE", 0.5)]),
    ("DE89370400440532013001", &[]),
    ("fe80::1%eth0", &[("fe80::1%eth0", "IP_ADDRESS", 0.6)]),
    ("(+1 44.8.61.7 x5", &[("44.8.61.7", "IP_ADDRESS", 0.6), ("x5", "US_DRIVER_LICENSE", 0.3)]),
    ("client 10.0.0.1 rate limited", &[("10.0.0.1", "IP_ADDRESS", 0.6)]),
    ("ip 256.1.2.3", &[]),
    ("2001:db8::1 and ::1", &[("2001:db8::1", "IP_ADDRESS", 0.6), ("::1", "IP_ADDRESS", 0.6)]),
    ("4b3d.c891.e0e8", &[("4b3d.c891.e0e8", "MAC_ADDRESS", 0.6), ("c891", "US_DRIVER_LICENSE", 0.3)]),
    ("mac 00:1a:2b:3c:4d:5e", &[("00:1a:2b:3c:4d:5e", "MAC_ADDRESS", 0.95)]),
    ("BC0897528 status=503", &[("BC0897528", "MEDICAL_LICENSE", 1.0), ("BC0897528", "US_DRIVER_LICENSE", 0.3), ("BC0897528", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1)]),
    ("certificate:FG5094139", &[("FG5094139", "MEDICAL_LICENSE", 1.0), ("FG5094139", "US_DRIVER_LICENSE", 0.3), ("FG5094139", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1)]),
    ("DEA AB1234560", &[("AB1234560", "US_DRIVER_LICENSE", 0.3), ("AB1234560", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1)]),
    ("MRN 69766848", &[("MRN 69766848", "MEDICAL_RECORD_NUMBER", 1.0), ("69766848", "US_BANK_NUMBER", 0.05), ("69766848", "US_DRIVER_LICENSE", 0.01)]),
    ("patient chart 4821937", &[("4821937", "MEDICAL_RECORD_NUMBER", 0.45), ("4821937", "US_DRIVER_LICENSE", 0.01)]),
    ("\t928984218  ", &[("928984218", "MEDICAL_RECORD_NUMBER", 0.1), ("928984218", "US_BANK_NUMBER", 0.05), ("928984218", "US_DRIVER_LICENSE", 0.01), ("928984218", "US_ITIN", 0.3), ("928984218", "US_PASSPORT", 0.05), ("928984218", "US_SSN", 0.05)]),
    ("(+299221234,", &[("(+299221234", "PHONE_NUMBER", 0.4), ("299221234", "MEDICAL_RECORD_NUMBER", 0.1), ("299221234", "US_BANK_NUMBER", 0.05), ("299221234", "US_DRIVER_LICENSE", 0.01), ("299221234", "US_PASSPORT", 0.05), ("299221234", "US_SSN", 0.05)]),
    ("+37362112345", &[("+37362112345", "PHONE_NUMBER", 0.4), ("37362112345", "US_BANK_NUMBER", 0.05), ("37362112345", "US_DRIVER_LICENSE", 0.01)]),
    ("call (202) 555-0147 now", &[("(202) 555-0147", "PHONE_NUMBER", 0.4)]),
    ("phone=+33 1 28 08 41 48\nprice=$205.47  price=$547.78", &[("+33 1 28 08 41 48", "PHONE_NUMBER", 0.75)]),
    ("x=(08) 91362 1234'", &[("(08) 91362 1234", "PHONE_NUMBER", 0.4), ("91362", "US_ZIP_CODE", 0.05), ("91362 1234", "US_ITIN", 0.05)]),
    ("tel 020 7946 0958", &[("020 7946 0958", "PHONE_NUMBER", 0.4)]),
    ("+49 30 901820", &[("+49 30 901820", "PHONE_NUMBER", 0.4), ("901820", "MEDICAL_RECORD_NUMBER", 0.1), ("901820", "US_DRIVER_LICENSE", 0.01)]),
    ("555-0147", &[]),
    ("at 2024-05-01 12:30:00", &[("2024-05-01", "DATE_TIME", 0.6)]),
    ("mobile +44 7700 900123 ext. 12", &[("900123", "MEDICAL_RECORD_NUMBER", 0.1), ("900123", "US_DRIVER_LICENSE", 0.01)]),
    ("example.com./patients/123", &[("example.com", "URL", 0.5)]),
    ("see https://portal.example.health/a?b=c", &[("https://portal.example.health/a?b=c", "URL", 0.6)]),
    ("link 'files.example.io'", &[("'files.example.io'", "URL", 0.85)]),
    ("REF-95402471", &[("REF-95402471", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1), ("REF-95402471", "US_REFERRAL_NUMBER", 0.1), ("95402471", "MEDICAL_RECORD_NUMBER", 0.1), ("95402471", "US_BANK_NUMBER", 0.05), ("95402471", "US_DRIVER_LICENSE", 0.01)]),
    ("33% referral INF3023415", &[("INF3023415", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1), ("INF3023415", "US_REFERRAL_NUMBER", 0.7)]),
    ("CLM-647532678", &[("CLM-647532678", "US_CLAIM_NUMBER", 0.1), ("CLM-647532678", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1), ("647532678", "MEDICAL_RECORD_NUMBER", 0.1), ("647532678", "US_BANK_NUMBER", 0.05), ("647532678", "US_DRIVER_LICENSE", 0.01), ("647532678", "US_PASSPORT", 0.05), ("647532678", "US_SSN", 0.05)]),
    ("claim number 123456789", &[("123456789", "MEDICAL_RECORD_NUMBER", 0.1), ("123456789", "US_BANK_NUMBER", 0.05), ("123456789", "US_CLAIM_NUMBER", 0.7), ("123456789", "US_DRIVER_LICENSE", 0.01), ("123456789", "US_PASSPORT", 0.05)]),
    ("PA-55450176 944.50.0000", &[("PA-55450176", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1), ("PA-55450176", "US_PRIOR_AUTHORIZATION_NUMBER", 0.1), ("55450176", "MEDICAL_RECORD_NUMBER", 0.1), ("55450176", "US_BANK_NUMBER", 0.05), ("55450176", "US_DRIVER_LICENSE", 0.01)]),
    ("prior auth: 1234567", &[("1234567", "MEDICAL_RECORD_NUMBER", 0.1), ("1234567", "US_DRIVER_LICENSE", 0.01), ("1234567", "US_PRIOR_AUTHORIZATION_NUMBER", 0.7)]),
    ("Rx137349392 port=51948", &[("Rx137349392", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1), ("Rx137349392", "US_PRESCRIPTION_NUMBER", 0.1), ("51948", "US_ZIP_CODE", 0.05)]),
    ("field[Rx891338841] 3/1905", &[("Rx891338841", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1), ("Rx891338841", "US_PRESCRIPTION_NUMBER", 0.1), ("3/1905", "DATE_TIME", 0.2)]),
    ("\tH54527177  ", &[("H54527177", "US_DRIVER_LICENSE", 0.3), ("H54527177", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1), ("H54527177", "US_PASSPORT", 0.1)]),
    ("a0912345678'", &[("a0912345678", "US_DRIVER_LICENSE", 0.3), ("a0912345678", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1)]),
    ("\t914 788339  ", &[("914 788339", "US_ITIN", 0.05), ("788339", "MEDICAL_RECORD_NUMBER", 0.1), ("788339", "US_DRIVER_LICENSE", 0.01)]),
    ("itin 912-78-1234", &[("912-78-1234", "US_ITIN", 0.85), ("912-78-1234", "US_SSN", 0.5)]),
    ("7xm0gj1fw96 9/6", &[("7xm0gj1fw96", "US_MBI", 0.3)]),
    ("mbi 1EG4-TE5-MK73", &[("1EG4-TE5-MK73", "US_MBI", 0.85)]),
    ("ssn 536-90-4399", &[("536-90-4399", "US_SSN", 0.85)]),
    ("ssn 123-45-6789", &[]),
    ("social security 078 05 1120", &[("078 05 1120", "PHONE_NUMBER", 0.4)]),
    ("member id W123456789", &[("W123456789", "US_DRIVER_LICENSE", 0.3), ("W123456789", "US_HEALTH_INSURANCE_MEMBER_ID", 0.45)]),
    ("a8.7.6.59 x5", &[("a8", "US_DRIVER_LICENSE", 0.3), ("7.6.59", "DATE_TIME", 0.6), ("x5", "US_DRIVER_LICENSE", 0.3)]),
    ("87/12/34/56'", &[("12/34", "DATE_TIME", 0.1)]),
    ("dob 1984-07-23", &[("1984-07-23", "DATE_TIME", 0.6)]),
    ("born 23-Jul-1984 at noon", &[("23-Jul-1984", "DATE_TIME", 0.6)]),
    ("uuid 0922b7d0-f04e-4634-8d17-0466b5f57b94", &[("0922b7d0-f04e-4634-8d17-0466b5f57b94", "UUID", 0.85)]),
    ("address: CA 90210", &[("CA 90210", "US_ZIP_CODE", 1.0)]),
    ("x=200 12345.", &[("12345", "US_ZIP_CODE", 0.05)]),
    ("zip 02139-4307", &[("02139-4307", "PHONE_NUMBER", 0.4), ("02139-4307", "US_SSN", 0.05), ("02139-4307", "US_ZIP_CODE", 0.4)]),
    ("passport A12345678", &[("A12345678", "US_DRIVER_LICENSE", 0.3), ("A12345678", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1), ("A12345678", "US_PASSPORT", 0.45)]),
    ("bank account 000123456789", &[("000123456789", "US_BANK_NUMBER", 0.4), ("000123456789", "US_DRIVER_LICENSE", 0.01)]),
    ("\t1-800-FLOWERS key=86E4D3CEA27D26934B48  ", &[]),
    ("status=500 price=$161.65 commit d32cbe54014c2b54b95523cf6941fa1c257c6f56", &[]),
    ("BTC: 3BHBXN457HJMWZQZDCE8ECTQ8NKDN52WEQ BUILD 4802.430", &[]),
    ("duration=6392ms build 9444.620 key=7C5A9DCC5DE5535F6A8E", &[]),
    ("{\"ssn\":\"536-90-4399\",\"name\":\"x\"}", &[("536-90-4399", "US_SSN", 0.5)]),
    ("billing CLM-630357973", &[("CLM-630357973", "US_CLAIM_NUMBER", 0.1), ("CLM-630357973", "US_HEALTH_INSURANCE_MEMBER_ID", 0.1), ("630357973", "MEDICAL_RECORD_NUMBER", 0.1), ("630357973", "US_BANK_NUMBER", 0.05), ("630357973", "US_DRIVER_LICENSE", 0.01), ("630357973", "US_PASSPORT", 0.05), ("630357973", "US_SSN", 0.05)]),
    ("Ünïcödé e-mail: zoë@example.de, tel ٠٢٠٧٩٤٦٠٩٥٨", &[("zoë@example.de", "EMAIL_ADDRESS", 1.0), ("example.de", "URL", 0.5), ("٠٢٠٧٩٤٦٠٩٥٨", "PHONE_NUMBER", 0.4)]),
];

#[test]
fn agrees_with_presidio() {
    let recognizers = Recognizers::new();
    for (text, want) in PRESIDIO {
        let mut hits = recognizers.scan(text);
        hits.sort_by(|a, b| (a.start, a.end, a.entity).cmp(&(b.start, b.end, b.entity)).then(a.score.total_cmp(&b.score)));
        let got: Vec<(&str, &str, f64)> = hits.iter().map(|h| (&text[h.start..h.end], h.entity, h.score)).collect();
        let same = got.len() == want.len()
            && got.iter().zip(want.iter()).all(|(g, w)| g.0 == w.0 && g.1 == w.1 && (g.2 - w.2).abs() < 1e-6);
        assert!(same, "{:?}\n got  {:?}\n want {:?}", text, got, want);
    }
}

#[test]
fn names_its_entities() {
    let entities = Recognizers::new().entities();
    assert_eq!(entities.len(), 24);
    for e in ["EMAIL_ADDRESS", "PHONE_NUMBER", "IBAN_CODE", "US_SSN", "MEDICAL_RECORD_NUMBER", "US_ZIP_CODE"] {
        assert!(entities.contains(&e), "{e}");
    }
}

#[test]
fn can_be_shared_between_threads() {
    fn shared<T: Sync + Send>() {}
    shared::<Recognizers>();
    let recognizers = Recognizers::new();
    let found = std::thread::scope(|s| {
        let a = s.spawn(|| recognizers.scan("ssn 536-90-4399").len());
        let b = s.spawn(|| recognizers.scan("call (202) 555-0147 now").len());
        (a.join().unwrap_or(0), b.join().unwrap_or(0))
    });
    assert_eq!(found, (recognizers.scan("ssn 536-90-4399").len(), recognizers.scan("call (202) 555-0147 now").len()));
}
