pub const SLOT_OPEN: char = '‹';
pub const SLOT_CLOSE: char = '›';

pub struct Family {
    pub weight: u64,
    pub header_percent: u64,
    pub templates: &'static [&'static str],
}

pub const HEADERS: &[&str] = &[
    "‹event_time› level=info ",
    "‹event_time› [‹level›] ",
    "<‹priority›>1 ‹event_time› ‹host› ‹service› ‹pid› - - ",
    "ts=‹event_time› lvl=‹level› svc=‹service› ",
    "‹level›|‹event_time›|‹service›|",
    "[‹service›-‹pid›] ‹event_clock› ‹level› ",
    "‹epoch_seconds›.‹milliseconds› ‹level› ",
];

pub const FAMILIES: &[Family] = &[
    Family { weight: 30, header_percent: 45, templates: APPLICATION },
    Family { weight: 14, header_percent: 0, templates: KEY_VALUE },
    Family { weight: 12, header_percent: 5, templates: DOCUMENTS },
    Family { weight: 9, header_percent: 20, templates: FAILURES },
    Family { weight: 7, header_percent: 20, templates: QUERIES },
    Family { weight: 10, header_percent: 10, templates: REQUESTS },
    Family { weight: 8, header_percent: 0, templates: CARE_NOTES },
    Family { weight: 8, header_percent: 30, templates: ACCESS },
    Family { weight: 4, header_percent: 0, templates: BARE },
    Family { weight: 5, header_percent: 20, templates: TRANSLATED },
    Family { weight: 45, header_percent: 50, templates: NEGATIVE },
];

const APPLICATION: &[&str] = &[
    "sending discharge summary for ‹person› to the portal inbox",
    "queued SMS reminder: hi ‹given›, your visit is tomorrow at ‹clock›",
    "intake form completed by ‹person› (born ‹birth_date›)",
    "matched incoming fax to chart of ‹person›, confidence 0.‹digits2›",
    "refill request from ‹person› routed to ‹honorific_family›",
    "caregiver ‹person› added as proxy for ‹person›",
    "could not reach ‹given› ‹family› at the number on file, trying again in ‹minutes›m",
    "lab panel ‹panel› resulted for ‹person›, flagged ‹flag›",
    "‹honorific_family› signed off on the note for ‹person›",
    "‹class_name› loaded chart for ‹person› in ‹number›ms",
    "‹package›.‹class_name›: no coverage found for ‹person›",
    "‹class_name›.‹method_name› failed for ‹person›: ‹constant›",
    "Rx ‹medication› ‹dose› mg for ‹person›, allergies: ‹allergen›",
    "PMH: ‹bait›. Seen by ‹honorific_family› on ‹care_date›.",
    "new patient account: ‹person›, ‹city›, preferred language ‹language›",
    "translation needed for ‹native›, interpreter booked for ‹care_date›",
    "rescheduled ‹person› from ‹care_date› to ‹care_date›",
    "insurance card uploaded by ‹person› for plan ‹organization›",
    "referral to ‹organization› created for ‹person›",
    "follow-up call completed with ‹native› via interpreter",
    "patient ‹native› arrived at front desk ‹desk›",
    "birthday greeting skipped for ‹given› (opted out)",
    "wait time ‹minutes› min for ‹person› exceeded the target",
    "duplicate chart suspected: ‹person› vs ‹person›",
    "message thread ‹thread› assigned to nurse ‹given›",
    "‹given› ‹family› moved from ‹city› to ‹city›, address change pending",
    "emergency contact ‹person› updated for patient ‹number›",
    "vaccination record imported for ‹person› from ‹organization›",
    "billing statement mailed to ‹person›, ‹city›",
    "prior visit on ‹care_date› found for ‹family›, ‹given›",
    "consent signed by ‹PERSON_UPPER› on ‹care_date›",
    "transport arranged for ‹person_lower› to ‹organization›",
    "‹native› の予約を確認しました",
    "telehealth link sent to ‹person› for ‹care_date› ‹clock›",
    "pharmacy pickup ready for ‹family› at ‹organization›",
];

const KEY_VALUE: &[&str] = &[
    "event=portal_signup full_name=\"‹person›\" city=‹city› plan=‹plan›",
    "action=chart_open clinician=‹handle› subject=\"‹person›\" reason=‹reason›",
    "op=merge kept=‹number› dropped=‹number› display=\"‹person›\"",
    "msg=\"reminder sent\" to_name=‹given› channel=sms attempt=‹small›",
    "patient_display=\"‹family›, ‹given›\" dob=‹birth_date› facility=‹organization›",
    "guarantor=\"‹person›\" balance=‹amount› status=‹status_word›",
    "requested_by=‹handle› approved_by=‹handle› scope=‹scope›",
    "kind=appointment patient_given=‹given› patient_family=‹family› starts=‹care_date›",
    "contact.name=\"‹native›\" contact.lang=‹language› consent=true",
    "ordering_provider=\"‹honorific_family›\" order=‹panel› priority=‹priority_word›",
    "event=address_verified name=\"‹person›\" town=‹city› result=ok",
    "user=‹handle› host=‹host› session=‹hex8› idle=‹minutes›m",
];

const DOCUMENTS: &[&str] = &[
    "{\"type\":\"patient.updated\",\"data\":{\"name\":\"‹person›\",\"birthDate\":\"‹birth_date›\",\"city\":\"‹city›\"}}",
    "{\"recipient\":{\"displayName\":\"‹person›\"},\"template\":\"‹template_name›\",\"retries\":‹small›}",
    "{\"actor\":\"‹handle›\",\"target\":{\"kind\":\"chart\",\"label\":\"‹person›\"},\"ok\":true}",
    "{\"given\":\"‹given›\",\"family\":\"‹family›\",\"lang\":\"‹language›\"}",
    "{\"caregiver\":\"‹native›\",\"relationship\":\"‹relationship›\"}",
    "{\"provider\":\"‹honorific_family›\",\"clinic\":\"‹organization›\",\"slots\":‹small›}",
    "{\"name\":[{\"use\":\"official\",\"family\":\"‹family›\",\"given\":[\"‹given›\"]}],\"gender\":\"‹gender›\"}",
    "{\"service\":\"‹service›\",\"latency_ms\":‹number›,\"status\":‹http_status›,\"region\":\"‹region›\"}",
];

const FAILURES: &[&str] = &[
    "‹exception›: could not normalize name '‹person›' (unexpected character at ‹small›)",
    "‹exception›: chart lock held by ‹handle› for patient ‹person›",
    "Traceback (most recent call last):\n  File \"/srv/app/‹module›.py\", line ‹number›, in ‹function›\nValueError: no coverage for ‹person›",
    "panic: duplicate key \"‹person›\" in roster map\n\ngoroutine ‹number› [running]:",
    "‹exception›: guardian ‹native› missing signature",
    "TypeError: Cannot read properties of undefined (reading '‹field›') at renderBanner (‹module›.js:‹number›:‹small›)",
    "‹exception› at ‹package›.‹class›.‹method›(‹class›.java:‹number›)",
];

const QUERIES: &[&str] = &[
    "SELECT id, mrn FROM patient WHERE family_name = '‹family›' AND given_name = '‹given›' LIMIT 1",
    "UPDATE contact SET display_name = '‹person›' WHERE id = ‹number›",
    "INSERT INTO caregiver (patient_id, name, phone) VALUES (‹number›, '‹person›', '‹phone›')",
    "select * from visits where provider_last = '‹family›' and visit_date >= '‹event_date›'",
    "DELETE FROM sessions WHERE expires_at < '‹event_time›'",
    "EXPLAIN ANALYZE SELECT count(*) FROM ‹table› WHERE created_at > now() - interval '‹small› days'",
];

const REQUESTS: &[&str] = &[
    "GET /api/v2/patients?name=‹person_url›&limit=‹small› ‹http_status›",
    "POST /portal/messages/‹number›/reply 201 user=‹handle›",
    "GET /files/home/‹handle›/exports/report-‹event_date›.csv 200",
    "GET /directory/people/‹handle› 404 ‹number›ms",
    "PUT /api/caregivers/‹number› {\"name\":\"‹person›\"} 204",
    "GET /static/‹asset› 200 ‹number›B",
    "C:\\Users\\‹handle›\\AppData\\Local\\‹service›\\logs\\app.log rotated",
    "/Users/‹handle›/Library/Caches/‹service› cleared ‹number› items",
    "s3://‹bucket›/uploads/‹handle›/‹hex8›.pdf stored",
    "GET /health 200 ‹number›ms",
];

const CARE_NOTES: &[&str] = &[
    "Pt ‹person› seen today for ‹complaint›. Denies ‹symptom›. RTC ‹small› wks.",
    "‹given› reports improvement since ‹care_date›; tolerating ‹medication›.",
    "Spoke with daughter ‹given› re: discharge plan; questions answered.",
    "Assessment: ‹condition›. Plan per ‹honorific_family›. Next visit ‹care_date›.",
    "Admitted ‹care_date› from ‹organization›. DOB ‹birth_date›. Name: ‹person›.",
    "patient ‹person_lower› states pain ‹small›/10, ambulating with walker",
    "Interpreter present for ‹native›; consent obtained verbally.",
    "Hx of ‹condition›, mother ‹given› also diagnosed age ‹small›‹digits1›.",
];

const ACCESS: &[&str] = &[
    "login succeeded for ‹handle› from ‹ip› using ‹auth_method›",
    "account ‹handle› asked for a new password",
    "role ‹role› granted to ‹handle› by ‹handle›",
    "dn: uid=‹handle›,ou=people,dc=clinic,dc=internal changed",
    "CN=‹person›,OU=Staff,DC=hospital,DC=local added to group ‹role›",
    "sudo: ‹handle› : TTY=pts/‹small› ; PWD=/home/‹handle› ; COMMAND=/usr/bin/‹command›",
    "badge ‹number› (‹person›) opened door ‹door›",
    "break-glass access by ‹handle› to record of ‹person›",
    "service account ‹service›-bot rotated key ‹hex8›",
];

const BARE: &[&str] = &[
    "‹person›",
    "‹native›",
    "‹family›",
    "‹handle›",
    "name: ‹person›",
    "‹person_lower›",
    "‹family›, ‹given_initial›.",
    "‹birth_date›",
];

const TRANSLATED: &[&str] = &[
    "Paciente ‹person› registrado en ‹city›, cita el ‹care_date›",
    "Patient ‹person› aus ‹city› wurde am ‹care_date› aufgenommen",
    "Пациент ‹native› записан на приём ‹care_date›",
    "患者 ‹native› 已登记，就诊日期 ‹care_date›",
    "Le patient ‹person› a annulé son rendez-vous du ‹care_date›",
    "환자 ‹native› 님 예약이 확인되었습니다",
    "ผู้ป่วย ‹native› นัดหมายวันที่ ‹care_date›",
    "المريض ‹native› راجع العيادة في ‹care_date›",
    "O paciente ‹person› foi transferido para ‹organization›",
];

const NEGATIVE: &[&str] = &[
    "‹service› ‹version› build ‹number› deployed to ‹region›",
    "pool '‹infrastructure_name›' has ‹small› idle connections",
    "consumer group ‹service›-‹infrastructure_name› lag=‹number›",
    "autoscaler: ‹service› replicas ‹small› -> ‹small›",
    "loaded plugin ‹library› ‹version›",
    "classpath entry /opt/‹service›/lib/‹library›-‹version›.jar",
    "  File \"/usr/local/lib/python3.11/site-packages/‹library›/‹module›.py\", line ‹number›, in ‹function›",
    "cache hit ratio ‹digits2›% for ‹service›",
    "certificate for ‹host› renews in ‹small› days",
    "‹bait› detected in report ‹number›, coding as ‹code›",
    "order placed: ‹bait› kit x‹small›",
    "font ‹font› unavailable, using ‹font›",
    "running ‹algorithm› on ‹number› nodes",
    "zone ‹region› health=green",
    "datacenter ‹infrastructure_name›-‹small› maintenance window ‹event_clock›",
    "job ‹job› finished in ‹number›ms",
    "GET /metrics 200 ‹number›ms",
    "token expires_at=‹epoch_seconds› refreshed",
    "schema migration ‹number›_‹table› applied",
    "‹method› /api/v1/‹table›/‹number› ‹http_status› ‹number›ms",
    "queue ‹queue› depth ‹number›",
    "feature flag ‹flag_name› enabled for ‹digits2›% of traffic",
    "release ‹version› tagged by ci",
    "topic ‹infrastructure_name›-events partition ‹small› rebalanced",
    "vendor catalog updated: ‹brand› ‹product_word› sku ‹hex8›",
    "‹bait› score computed for encounter ‹number›",
    "event time ‹event_time› skew ‹small›ms",
    "kubelet: pulled image ‹library›:‹version› in ‹number›ms",
    "‹exception› in ‹class_name›.‹method_name›: ‹constant›",
    "    at ‹package›.‹class_name›.‹method_name›(‹class_name›.java:‹number›)",
    "    at ‹package›.‹class_name›$‹class_name›.‹method_name›(‹class_name›.kt:‹number›)",
    "registered bean ‹method_name›‹class_name› of type ‹package›.‹class_name›",
    "‹class_name› transitioned ‹constant› -> ‹constant›",
    "status=‹constant› previous=‹constant› actor=system",
    "state machine ‹snake_name›: ‹constant›",
    "worker ‹kebab_name›-‹hex8› picked up ‹class_name› #‹number›",
    "  File \"/srv/app/‹snake_name›/‹snake_name›.py\", line ‹number›, in ‹snake_name›",
    "SELECT ‹column›, ‹column› FROM ‹table› WHERE ‹column› = $1 LIMIT ‹small›",
    "UPDATE ‹table› SET ‹column› = now(), ‹column› = $2 WHERE id = $1",
    "INSERT INTO ‹table› (‹column›, ‹column›) VALUES ($1, $2) RETURNING id",
    "DELETE FROM ‹table› WHERE ‹column› < now() - interval '‹small› days'",
    "CREATE INDEX CONCURRENTLY idx_‹table›_‹column› ON ‹table› (‹column›)",
    "missing required property '‹lower_camel_name›' on ‹class_name›",
    "unknown enum value ‹constant› for field ‹lower_camel_name›",
    "deserialized ‹class_name› in ‹number›µs",
    "‹lower_camel_name›=‹constant› ‹lower_camel_name›=‹small›",
    "metric ‹snake_name›_total{service=\"‹service›\"} ‹number›",
    "span ‹class_name›/‹method_name› duration ‹number›ms",
    "Rx ‹medication› ‹dose› mg ‹frequency›, allergies: ‹allergen›",
    "PMH: ‹bait›, ‹condition›. Plan: ‹panel› and ‹panel›",
    "dispensed ‹medication› ‹dose› mg x‹small›, ‹frequency›",
    "interaction check ‹medication› + ‹medication›: ‹flag›",
    "allergy list updated: ‹allergen›, ‹allergen›",
    "‹panel› ordered, ‹medication› held pending results",
    "ICD-10 ‹code› mapped to ‹bait›",
    "‹constant›: ‹class_name› rejected by ‹kebab_name›",
    "{\"type\":\"‹class_name›\",\"state\":\"‹constant›\",\"attempt\":‹small›}",
    "{\"‹lower_camel_name›\":\"‹constant›\",\"‹lower_camel_name›\":‹number›}",
];

pub const LEVELS: &[&str] = &["INFO", "WARN", "ERROR", "DEBUG", "info", "warn", "error", "notice"];
pub const SERVICES: &[&str] = &["intake-api", "scheduler", "notify-worker", "chart-svc", "billing-core", "portal-bff", "rx-gateway", "fax-ingest", "identity", "audit-sink"];
pub const HOSTS: &[&str] = &["app-03.int", "ip-10-4-2-17", "worker-b2", "edge-1.prod", "db-replica-2", "node-7f3c"];
pub const REGIONS: &[&str] = &["us-east-1", "eu-west-3", "ap-south-1", "westus2", "northeurope", "us-central1", "me-south-1"];
pub const INFRASTRUCTURE_NAMES: &[&str] = &["denver", "atlas", "orion", "boston", "aurora", "sirius", "denali", "sequoia", "kingston", "harper", "logan", "lyra", "geneva", "darwin", "regina", "carson"];
pub const LIBRARIES: &[&str] = &["grpcio", "requests", "netty", "guava", "lombok", "hibernate", "mockito", "cassandra-driver", "kafka-clients", "elasticsearch", "sinatra", "flask", "django", "rails", "pandas", "tensorflow"];
pub const MODULES: &[&str] = &["handlers", "views", "client", "pool", "serializers", "router", "worker", "models"];
pub const FUNCTIONS: &[&str] = &["dispatch", "handle_request", "urlopen", "_send", "process_batch", "render", "commit"];
pub const PACKAGES: &[&str] = &["org.clinic.portal", "com.acme.billing", "io.health.sched", "net.lab.ingest"];
pub const CLASSES: &[&str] = &["RosterService", "ChartRepository", "ClaimMapper", "NotifyJob", "AuditWriter"];
pub const METHODS: &[&str] = &["load", "save", "map", "run", "flush"];
pub const EXCEPTIONS: &[&str] = &["IllegalArgumentException", "IntegrityError", "ValidationError", "NullPointerException", "ConflictException"];
pub const BAIT: &[&str] = &[
    "Parkinson's disease", "Alzheimer's dementia", "Crohn's flare", "Addison's disease", "Kaposi sarcoma", "Lyme serology", "Raynaud phenomenon",
    "Sjögren syndrome", "Wilms tumor", "Kawasaki disease", "Guillain-Barré syndrome", "Meniere disease", "Barrett esophagus", "Paget disease",
    "Marfan syndrome", "Dupuytren contracture", "Chiari malformation", "Wernicke encephalopathy", "Tinel sign", "Babinski reflex", "Romberg test",
    "Snellen chart", "Mallampati class", "Child-Pugh score", "Epley maneuver", "Whipple procedure", "Nissen fundoplication", "Broviac catheter",
    "Penrose drain", "Doppler ultrasound", "Wells criteria", "Gleason score",
];
pub const FONTS: &[&str] = &["Bodoni", "Didot", "Rockwell", "Tahoma", "Verdana", "Calibri", "Palatino", "Roboto", "Open Sans", "Lato", "Montserrat", "Menlo", "Courier New"];
pub const ALGORITHMS: &[&str] = &["Kruskal", "Tarjan", "Viterbi decoding", "Cholesky factorization", "Rabin-Karp search", "Bloom filter rebuild", "Kalman smoothing", "Levenshtein matching", "Huffman encoding", "Markov chain sampling", "Gaussian blur", "Lamport clocks"];
pub const BRANDS: &[&str] = &["Johnson & Johnson", "Abbott", "Philips", "Siemens Healthineers", "Medtronic", "Stryker", "Baxter", "Dell", "Honeywell", "Zimmer Biomet", "Olympus", "Logitech"];
pub const PRODUCT_WORDS: &[&str] = &["gauze", "infusion set", "monitor", "laptop", "glucometer", "pump"];
pub const TABLES: &[&str] = &["encounters", "claims", "orders", "slots", "messages", "audit_events"];
pub const QUEUES: &[&str] = &["hl7-in", "fax-out", "sms-retry", "claims.submit"];
pub const JOBS: &[&str] = &["nightly-export", "eligibility-sync", "purge-sessions", "reindex-charts"];
pub const FLAG_NAMES: &[&str] = &["new_banner", "fast_checkin", "dark_mode", "bulk_refill"];
pub const PANELS: &[&str] = &["CBC", "BMP", "lipid panel", "HbA1c", "TSH", "urinalysis"];
pub const FLAGS: &[&str] = &["high", "low", "critical", "normal"];
pub const LANGUAGES: &[&str] = &["es", "vi", "ar", "zh", "ru", "ko", "th", "fr", "pt", "am", "hi", "he"];
pub const REASONS: &[&str] = &["treatment", "billing", "audit", "care-coordination"];
pub const PLANS: &[&str] = &["bronze", "silver", "gold", "medicaid", "ppo-2"];
pub const STATUS_WORDS: &[&str] = &["open", "paid", "overdue", "disputed"];
pub const SCOPES: &[&str] = &["read:chart", "write:orders", "admin", "read:billing"];
pub const PRIORITY_WORDS: &[&str] = &["routine", "stat", "asap"];
pub const TEMPLATE_NAMES: &[&str] = &["appt_reminder_v3", "lab_ready", "balance_due", "welcome"];
pub const RELATIONSHIPS: &[&str] = &["mother", "spouse", "son", "guardian", "friend"];
pub const GENDERS: &[&str] = &["female", "male", "other", "unknown"];
pub const FIELDS: &[&str] = &["preferredName", "mrn", "coverage", "address"];
pub const ASSETS: &[&str] = &["app.3f9a.js", "logo.svg", "main.css", "fonts/inter.woff2"];
pub const BUCKETS: &[&str] = &["clinic-docs-prod", "intake-scans", "exports-tmp"];
pub const AUTH_METHODS: &[&str] = &["password+totp", "saml", "webauthn", "oidc"];
pub const ROLES: &[&str] = &["billing-admin", "nurse", "front-desk", "physician", "auditor"];
pub const COMMANDS: &[&str] = &["systemctl", "journalctl", "tail", "psql"];
pub const DOORS: &[&str] = &["pharmacy-2", "lab-north", "records-room", "loading-dock"];
pub const COMPLAINTS: &[&str] = &["cough", "knee pain", "headache", "rash", "fatigue"];
pub const SYMPTOMS: &[&str] = &["fever", "chest pain", "nausea", "dyspnea"];
pub const MEDICATIONS: &[&str] = &[
    "metformin", "lisinopril", "atorvastatin", "albuterol", "sertraline", "amlodipine", "omeprazole", "levothyroxine", "losartan",
    "hydrochlorothiazide", "prednisone", "warfarin", "insulin glargine", "montelukast", "tamsulosin", "duloxetine", "pantoprazole",
    "furosemide", "clopidogrel", "escitalopram", "Eliquis", "Ozempic", "Lipitor", "Synthroid", "Xarelto", "Humira", "Keytruda",
];
pub const DOSES: &[&str] = &["5", "10", "20", "25", "40", "50", "81", "100", "250", "500", "1000"];
pub const FREQUENCIES: &[&str] = &["daily", "BID", "TID", "q8h", "PRN", "at bedtime", "weekly"];
pub const ALLERGENS: &[&str] = &["penicillin", "sulfa", "shellfish", "peanuts", "iodine contrast", "NKDA", "codeine", "eggs"];
pub const IDENTIFIER_WORDS: &[&str] = &[
    "Account", "Batch", "Bridge", "Buffer", "Cache", "Channel", "Claim", "Client", "Cluster", "Config", "Consent", "Context", "Coverage",
    "Cursor", "Delivery", "Device", "Digest", "Document", "Encounter", "Event", "Export", "Factory", "Feed", "Filter", "Gateway", "Guard",
    "Index", "Inbox", "Ledger", "Lease", "Loader", "Lookup", "Mapper", "Message", "Metric", "Notice", "Order", "Outbox", "Packet", "Parser",
    "Payload", "Pipeline", "Policy", "Portal", "Probe", "Profile", "Provider", "Proxy", "Queue", "Reader", "Record", "Referral", "Registry",
    "Relay", "Renewal", "Report", "Request", "Resolver", "Result", "Retry", "Roster", "Route", "Rule", "Sender", "Session", "Shard", "Sink",
    "Slot", "Snapshot", "Source", "Stream", "Sync", "Task", "Tenant", "Ticket", "Timer", "Token", "Tracker", "Upload", "Validator", "Visit",
    "Watcher", "Writer", "Billing", "Triage", "Pharmacy", "Imaging", "Lab", "Chart", "Intake", "Eligibility", "Prior", "Auth", "Fax",
];
pub const STATES: &[&str] = &[
    "PENDING", "ACTIVE", "SUSPENDED", "VERIFIED", "EXPIRED", "QUEUED", "REJECTED", "ARCHIVED", "IN_PROGRESS", "ON_HOLD", "FAILED",
    "COMPLETED", "CANCELLED", "RETRYING", "DRAFT", "SIGNED", "VOIDED", "TIMEOUT", "UNAUTHORIZED", "NOT_FOUND", "DENIED", "APPROVED",
];
pub const METHOD_VERBS: &[&str] = &["load", "save", "find", "resolve", "apply", "handle", "build", "fetch", "submit", "verify", "sync", "emit"];
pub const CONDITIONS: &[&str] = &["type 2 diabetes", "hypertension", "asthma", "CKD stage 3", "migraine"];
pub const CODES: &[&str] = &["G20", "F02.80", "K50.90", "E05.00", "C81.90"];
pub const HTTP_METHODS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH"];
pub const HTTP_STATUSES: &[&str] = &["200", "201", "204", "400", "404", "409", "500", "503"];
pub const RESERVED_DOMAINS: &[&str] = &["example.org", "example.net", "example.com"];
