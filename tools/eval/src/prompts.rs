use crate::templates::Category;

pub const CATEGORIES: &[Category] = &[
    Category { name: "prompt_question", weight: 30, log_header_percent: 0, templates: QUESTIONS },
    Category { name: "prompt_note", weight: 20, log_header_percent: 0, templates: CLINICAL_NOTES },
    Category { name: "prompt_tool_result", weight: 20, log_header_percent: 0, templates: TOOL_RESULTS },
    Category { name: "prompt_pasted_code", weight: 15, log_header_percent: 0, templates: PASTED_CODE },
    Category { name: "prompt_clean", weight: 35, log_header_percent: 0, templates: CLEAN },
];

pub fn field_for(category: &str) -> &'static str {
    match category {
        "prompt_tool_result" => "messages[tool].content",
        _ => "messages[user].content",
    }
}

const QUESTIONS: &[&str] = &[
    "Can you draft a short letter to ‹name› reminding them their follow-up is on ‹visit_date›? Their number is ‹phone›.",
    "My patient ‹name›, DOB ‹dob›, keeps asking whether ‹med› interacts with grapefruit. How should I explain it simply?",
    "Summarize this for the referral: ‹name› (MRN ‹mrn›) has ‹cond› and was seen for ‹symptom›.",
    "Write a polite email to ‹email› explaining that the prior auth for ‹name› was denied.",
    "What ICD-10 code fits ‹cond›? It's for ‹first› ‹last›, born ‹dob_iso›.",
    "Help me fill out the insurance appeal for member ‹member›, patient ‹name›, claim ‹claim›.",
    "Translate into Spanish for ‹name›: your lab results from ‹visit_date› are normal, call ‹phone› with questions.",
    "Is it normal that ‹first›'s ‹lab› came back high? She is ‹age› and takes ‹med›.",
    "I need a discharge instruction sheet for ‹name› at ‹street›, ‹csz›. Keep it at a sixth grade reading level.",
    "Rewrite this voicemail script so it's HIPAA friendly: Hi ‹first›, this is Dr. ‹dr_last›'s office about your results.",
    "The patient's SSN is ‹ssn› and the portal won't accept it. What format does it want?",
    "Draft a text message to ‹phone› letting ‹first› know the pharmacy has Rx ‹rx› ready.",
    "Which specialist should ‹name› see for ‹symptom› after a fall on ‹visit_date›?",
    "Please check my math: ‹name› owes $‹amount› after the payer covered claim ‹claim›.",
    "Make a care plan checklist for ‹name› (DOB ‹dob_slash›), recently diagnosed with ‹cond›.",
    "Can you turn these notes into a SOAP note? Patient ‹last_first›, seen ‹visit_date› for ‹symptom›.",
];

const CLINICAL_NOTES: &[&str] = &[
    "Clean this up into a proper note:\n\npt ‹name› ‹age›‹sexw› w/ hx ‹cond›, ‹cond2›\nc/o ‹symptom› x3 days\nmeds: ‹med›\nallergies: ‹allergy›\nplan: ‹plan›, f/u ‹visit_date›",
    "Here is the H&P, please summarize in three bullets.\n\nName: ‹name›\nDOB: ‹dob›\nMRN: ‹mrn›\nChief complaint: ‹symptom›\nHistory: longstanding ‹cond› on ‹med›.\nAssessment: likely exacerbation.\nPlan: ‹plan›.",
    "Pasting the triage note below, what questions did the nurse miss?\n\n‹visit_dt› called by ‹name› (‹phone›) reporting ‹symptom›. Lives at ‹street›, ‹city›. Daughter ‹q_name› is the contact.",
    "Convert to a patient-friendly summary:\n\nPatient: ‹last_first›\nInsurance ID: ‹member›\nDx: ‹cond›\nLabs ‹visit_date›: ‹lab› elevated\nSeen by Dr. ‹dr_name›",
    "Discharge summary draft, fix grammar only:\n‹name› was admitted on ‹visit_date› with ‹symptom› and discharged home to ‹street_unit›, ‹csz›. Follow up with Dr. ‹dr_last› in two weeks.",
    "Progress note for ‹first› ‹last› (‹mrn›):\nS: reports ‹symptom›, worse at night\nO: vitals stable\nA: ‹cond›\nP: ‹plan›\nPlease expand each section.",
    "Referral letter, make it more formal:\n\nDear Dr. ‹dr_last›,\nI am referring ‹name›, born ‹dob_long›, for evaluation of ‹symptom›. Contact: ‹email›.",
    "Medication reconciliation, flag anything odd:\nPatient ‹name_uc›\nDOB ‹dob_iso›\n- ‹med›\n- ‹med›\nPharmacy phone ‹phone›",
];

const TOOL_RESULTS: &[&str] = &[
    r#"{"resourceType":"Patient","id":"‹uuid›","name":[{"family":"‹last›","given":["‹first›"]}],"birthDate":"‹dob_iso›","telecom":[{"system":"phone","value":"‹phone›"}]}"#,
    r#"{"patient":{"mrn":"‹mrn›","name":"‹name›","dob":"‹dob_iso›"},"appointments":[{"date":"‹visit_date_iso›","provider":"Dr. ‹dr_last›","status":"booked"}]}"#,
    r#"{"results":[{"test":"‹lab›","value":"‹n›","flag":"H"}],"ordered_by":"‹dr_name›","patient_name":"‹name›"}"#,
    r#"{"coverage":{"member_id":"‹member›","subscriber":"‹name›","payer":"Acme Health","status":"active"},"checked_at":"‹ts›"}"#,
    r#"{"matches":[{"name":"‹name›","email":"‹email›","address":"‹street›, ‹csz›","score":‹pct›}],"query_ms":‹ms›}"#,
    r#"{"claim":"‹claim›","patient":{"first":"‹first›","last":"‹last›","ssn":"‹ssn›"},"amount":‹amount›,"state":"denied"}"#,
    r#"{"encounter":{"id":"‹uuid›","reason":"‹symptom›","diagnosis":"‹cond›"},"patient":{"name":"‹name›","phone":"‹phone›"}}"#,
    r#"{"prescriptions":[{"rx":"‹rx›","drug":"‹med›","patient":"‹name›","pharmacy_phone":"‹phone›"}],"count":1}"#,
];

const PASTED_CODE: &[&str] = &[
    "Why does this fail?\n\n‹ts› ‹level› ‹svc› lookup failed for patient ‹name› mrn=‹mrn›: timeout after ‹ms›ms",
    "Here's the stack trace from staging:\n\nException in thread \"main\" java.lang.IllegalStateException: duplicate record for ‹email›\n\tat ‹cls›.save(Repository.java:‹n›)",
    "This query returns nothing, any idea?\n\nSELECT * FROM patients WHERE last_name = '‹last›' AND dob = '‹dob_iso›';",
    "Can you refactor this test fixture?\n\nconst patient = { name: \"‹name›\", phone: \"‹phone›\", ssn: \"‹ssn›\" };",
    "Our webhook logged this body, is the JSON valid?\n\n{\"to\": \"‹email›\", \"patient\": \"‹name›\", \"appointment\": \"‹visit_date_iso›\"}",
    "Explain this nginx log line: ‹ip› - - [‹nginx_ts›] \"GET /api/v1/patients/‹mrn› HTTP/1.1\" ‹status› ‹n›",
    "Fix the regex so it matches this sample: ‹name› <‹email›> called from ‹phone›",
    "The CSV import breaks on this row, why?\n\nfirst,last,dob,zip\n‹first›,‹last›,‹dob_slash›,‹zip›",
];

const CLEAN: &[&str] = &[
    "What is the usual starting dose of ‹med› for an adult with ‹cond›?",
    "Explain the difference between ‹cond› and ‹cond2› in plain language.",
    "Write a short patient handout about managing ‹symptom› at home.",
    "Which labs are typically ordered to monitor ‹cond›? I was thinking ‹lab›.",
    "Summarize the guidelines for screening ‹lab› in adults over 50.",
    "How does the ‹algo› work? Explain it with a small example.",
    "Refactor this function to be more readable:\n\nfn total(items: &[u64]) -> u64 { items.iter().fold(0, |sum, item| sum + item) }",
    "Why does ‹tech› log `‹err›` on startup, and how do I fix it?",
    "Give me a SQL query that counts appointments per day for the last ‹n› days.",
    "What does ‹eponym_dx› mean, and how is it usually treated?",
    "Draft a team announcement that the ‹svc› service moves to ‹region› next week.",
    "Is a ‹eponym_score› considered normal?",
    "Write unit tests for a function that validates ‹icd› style diagnosis codes.",
    "What are common side effects of ‹med›?",
    "Explain what HTTP status ‹status› means for a ‹method› to ‹route›.",
    "Suggest a schema for storing ‹lab› results with units and reference ranges.",
];
