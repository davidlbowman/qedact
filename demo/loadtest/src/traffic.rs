//! Synthetic telemetry of a busy clinic's backend, as its services' OpenTelemetry SDKs export it.
//!
//! Most of it is what real services log: templated messages with ids, timestamps and durations
//! in them, HTTP routes and concrete paths, SQL, cache keys, queue names, user agents, pod names,
//! stack traces, and structured JSON log lines. So most texts are unique, while their words come
//! from a small vocabulary. A few percent carry PHI, logged by accident: names, dates of birth,
//! phone numbers, emails and addresses, interpolated into messages, SQL, span names and JSON.
//!
//! Everything is fictional and generated here, from lists of its own, by a seeded generator.

use otlp::{Message, Signal};

/// splitmix64: small, fast, and good enough for test data.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(0x2545_F491_4F6C_DD1D))
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }

    pub fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.below(high - low + 1)
    }

    pub fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len() as u64) as usize]
    }

    pub fn chance(&mut self, p: f64) -> bool {
        ((self.next() >> 11) as f64) / ((1u64 << 53) as f64) < p
    }

    pub fn hex(&mut self, n: usize) -> String {
        let digits = b"0123456789abcdef";
        let mut s = String::with_capacity(n);
        for _ in 0..n {
            s.push(digits[self.below(16) as usize] as char);
        }
        s
    }

    pub fn digits(&mut self, n: usize) -> String {
        let mut s = String::with_capacity(n);
        s.push((b'1' + self.below(9) as u8) as char);
        for _ in 1..n {
            s.push((b'0' + self.below(10) as u8) as char);
        }
        s
    }

    pub fn alnum(&mut self, n: usize) -> String {
        let chars = b"abcdefghijklmnopqrstuvwxyz0123456789";
        let mut s = String::with_capacity(n);
        for _ in 0..n {
            s.push(chars[self.below(chars.len() as u64) as usize] as char);
        }
        s
    }

    pub fn uuid(&mut self) -> String {
        format!("{}-{}-4{}-{}{}-{}", self.hex(8), self.hex(4), self.hex(3), self.pick(&["8", "9", "a", "b"]), self.hex(3), self.hex(12))
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }

    /// A duration as services print it.
    pub fn duration(&mut self) -> String {
        match self.below(5) {
            0 => format!("{}ms", self.range(1, 900)),
            1 => format!("{}.{}ms", self.range(0, 300), self.below(10)),
            2 => format!("{}.{:03}s", self.range(0, 12), self.below(1000)),
            3 => format!("{}µs", self.range(80, 9999)),
            _ => format!("{}ms", self.range(1, 60)),
        }
    }

    /// A timestamp from a few days in late 2026.
    pub fn timestamp(&mut self) -> String {
        format!(
            "2026-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
            self.range(11, 12),
            self.range(1, 28),
            self.below(24),
            self.below(60),
            self.below(60),
            self.below(1000)
        )
    }

    pub fn internal_ip(&mut self) -> String {
        format!("10.{}.{}.{}", self.below(8), self.below(256), self.range(2, 254))
    }
}

// Fictional people, places and contacts, with lists of this crate's own.
const FIRST: &[&str] = &[
    "Elena", "Marcus", "Fatima", "Wei", "Olga", "Rahul", "Siobhan", "Tobias", "Aaliyah", "Diego", "Hana", "Kofi", "Margarethe",
    "Ibrahim", "Lucia", "Bjorn", "Ngozi", "Pavel", "Rosalind", "Tariq", "Ximena", "Dmitri", "Esther", "Joaquin", "Keiko",
    "Lorenzo", "Mireille", "Obinna", "Saoirse", "Thanh", "Gwendolyn", "Hamza", "Ines", "Jasper", "Lakshmi", "Malik", "Noor",
    "Oskar", "Paloma", "Rhys", "Svetlana", "Teodora", "Umar", "Vivienne", "Wendell", "Yara", "Zoltan", "Agnieszka", "Bongani",
    "Clementine", "Desmond", "Eilidh", "Florian", "Grace", "Harold", "Isabel", "James", "Kathleen", "Linda", "Michael", "Nancy",
    "Patricia", "Robert", "Susan", "Thomas", "Victor", "William",
];
const LAST: &[&str] = &[
    "Gutierrez", "Okonkwo", "Lindgren", "Chowdhury", "Fontaine", "Kaczmarek", "Mwangi", "Nguyen", "Oyelowo", "Rasmussen",
    "Takahashi", "Vasquez", "Whitfield", "Yilmaz", "Zhang", "Bianchi", "Delgado", "Eriksen", "Haddock", "Ivanova", "Jablonski",
    "Kapoor", "Lefebvre", "Moreno", "Nakashima", "O'Connell", "Petrakis", "Quintero", "Rinaldi", "Sato", "Thornbury", "Ulloa",
    "Vandermeer", "Wojcik", "Xu", "Yamamoto", "Zapata", "Adeyemi", "Brandt", "Castillo", "Dubois", "Engstrom", "Ferreira",
    "Gallagher", "Hoffmann", "Iqbal", "Johansson", "Kim", "Larsen", "Mendoza", "Novotny", "Olsen", "Pham", "Romero", "Smith",
    "Johnson", "Williams", "Brown", "Miller", "Davis", "Wilson", "Taylor", "Clark", "Lewis", "Walker",
];
const STREETS: &[&str] = &["Larkspur Ln", "Old Mill Rd", "Cedar Hollow Dr", "Quarry St", "Bayview Ave", "Juniper Ct", "Harbor Way", "Foxglove Pl"];
const CITIES: &[&str] = &["Millbrook", "Ashford", "Port Calder", "Riverton", "Glenhaven", "Easton Falls", "Marlow", "Sutter Creek"];
const MONTHS: &[&str] = &["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// A fictional person and their contacts.
pub struct Person {
    pub first: &'static str,
    pub last: &'static str,
    pub year: u64,
    pub month: u64,
    pub day: u64,
    pub phone: String,
    pub email: String,
    pub street: String,
    pub city: &'static str,
    pub mrn: String,
}

impl Person {
    pub fn new(r: &mut Rng) -> Person {
        let first = r.pick(FIRST);
        let last = r.pick(LAST);
        let email = format!("{}.{}{}@{}", first.to_lowercase(), last.to_lowercase().replace('\'', ""), r.below(100), r.pick(&["example.com", "example.net", "example.org"]));
        Person {
            first,
            last,
            year: r.range(1938, 2019),
            month: r.range(1, 12),
            day: r.range(1, 28),
            phone: format!("({}) 555-01{:02}", r.range(201, 989), r.below(100)),
            email,
            street: format!("{} {}", r.range(10, 9899), r.pick(STREETS)),
            city: r.pick(CITIES),
            mrn: r.digits(8),
        }
    }

    pub fn name(&self) -> String {
        format!("{} {}", self.first, self.last)
    }

    pub fn dob(&self, r: &mut Rng) -> String {
        match r.below(3) {
            0 => format!("{}-{:02}-{:02}", self.year, self.month, self.day),
            1 => format!("{:02}/{:02}/{}", self.month, self.day, self.year),
            _ => format!("{} {}, {}", MONTHS[(self.month - 1) as usize], self.day, self.year),
        }
    }
}

/// How often things carry PHI.
#[derive(Clone, Copy)]
pub struct Rates {
    /// A log message that interpolates a patient's or a clinician's details.
    pub log_phi: f64,
    /// A span that does: in its name, SQL, path or an attribute.
    pub span_phi: f64,
}

pub const DEFAULT_RATES: Rates = Rates { log_phi: 0.03, span_phi: 0.01 };

struct Service {
    name: &'static str,
    pods: Vec<String>,
}

pub struct Traffic {
    r: Rng,
    rates: Rates,
    services: Vec<Service>,
}

const SERVICES: &[&str] = &[
    "api-gateway", "scheduling-svc", "ehr-core", "billing-svc", "lab-integration", "pharmacy-svc", "notify-svc", "auth-svc", "fhir-adapter",
    "imaging-svc",
];

// Span kinds and status codes, from opentelemetry/proto.
const INTERNAL: u64 = 1;
const SERVER: u64 = 2;
const CLIENT: u64 = 3;
const PRODUCER: u64 = 4;
const STATUS_ERROR: u64 = 2;

/// A string `AnyValue`.
fn s(text: &str) -> Message {
    let mut v = Message::new();
    v.string(1, text);
    v
}

fn kv(key: &str, value: &Message) -> Message {
    let mut m = Message::new();
    m.string(1, key).message(2, value);
    m
}

fn array(items: &[Message]) -> Message {
    let mut list = Message::new();
    for i in items {
        list.message(1, i);
    }
    let mut v = Message::new();
    v.message(5, &list);
    v
}

const ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/v2/patients/{id}"),
    ("GET", "/api/v2/patients/{id}/appointments"),
    ("GET", "/api/v2/appointments/{id}"),
    ("POST", "/api/v2/appointments"),
    ("PATCH", "/api/v2/appointments/{id}"),
    ("GET", "/api/v2/providers/{id}/schedule"),
    ("GET", "/api/v2/encounters/{id}/notes"),
    ("POST", "/api/v2/encounters/{id}/notes"),
    ("GET", "/api/v2/labs/orders/{id}"),
    ("POST", "/api/v2/labs/results"),
    ("GET", "/api/v2/claims/{id}"),
    ("POST", "/api/v2/claims/{id}/submit"),
    ("GET", "/api/v2/prescriptions/{id}"),
    ("POST", "/api/v2/prescriptions/{id}/refill"),
    ("GET", "/healthz"),
    ("GET", "/metrics"),
    ("POST", "/oauth/token"),
    ("GET", "/fhir/R4/Patient/{id}"),
    ("GET", "/fhir/R4/Observation"),
    ("POST", "/api/v2/messages/send"),
];

const AGENTS: &[&str] = &[
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15",
    "ClinicPortal/5.3.1 (iPhone; iOS 18.1; Scale/3.00)",
    "ClinicPortal/5.3.0 (Android 15; Pixel 8)",
    "okhttp/4.12.0",
    "python-requests/2.32.3",
    "Go-http-client/1.1",
    "kube-probe/1.31",
    "Prometheus/2.54.1",
];

const TABLES: &[&str] = &["appointments", "patients", "encounters", "lab_orders", "lab_results", "claims", "prescriptions", "providers", "audit_log", "messages", "slots", "insurance_plans"];

const QUEUES: &[&str] = &["appointment-events", "lab-results", "claim-status", "notifications.outbound", "hl7.inbound", "audit.events", "rx-refills"];

const ERRORS: &[(&str, &str)] = &[
    ("java.net.SocketTimeoutException", "Read timed out after {ms} ms"),
    ("org.postgresql.util.PSQLException", "ERROR: duplicate key value violates unique constraint \"appointments_pkey\" Detail: Key (id)=({id}) already exists."),
    ("io.grpc.StatusRuntimeException", "DEADLINE_EXCEEDED: deadline exceeded after {s}s. [closed=[], open=[[remote_addr={ip}:50051]]]"),
    ("com.clinic.billing.EligibilityException", "payer {payer} returned AAA*N**72 for request {id}"),
    ("java.lang.IllegalStateException", "slot {id} already booked for provider {id2}"),
    ("redis.exceptions.ConnectionError", "Error 111 connecting to redis-cache.clinic.svc:6379. Connection refused."),
    ("ValueError", "invalid literal for int() with base 10: '{hex}'"),
    ("KeyError", "'appointment_type'"),
    ("TimeoutError", "upstream lab-integration did not respond within {ms}ms"),
    ("HL7ParseError", "segment PID field 5 malformed in message {msgid}"),
];

const PAYERS: &[&str] = &["AETNA", "BCBS-TX", "CIGNA", "HUMANA", "UHC", "MEDICARE-B", "MEDICAID-CA", "KAISER"];

const STACK: &str = "\tat java.base/sun.nio.ch.NioSocketImpl.timedRead(NioSocketImpl.java:288)
\tat java.base/sun.nio.ch.NioSocketImpl.implRead(NioSocketImpl.java:314)
\tat java.base/java.net.Socket$SocketInputStream.read(Socket.java:1099)
\tat org.postgresql.core.VisibleBufferedInputStream.readMore(VisibleBufferedInputStream.java:161)
\tat org.postgresql.core.PGStream.receiveChar(PGStream.java:467)
\tat org.postgresql.core.v3.QueryExecutorImpl.processResults(QueryExecutorImpl.java:2155)
\tat com.zaxxer.hikari.pool.ProxyPreparedStatement.executeQuery(ProxyPreparedStatement.java:52)
\tat com.clinic.scheduling.repo.SlotRepository.findOpenSlots(SlotRepository.java:";

impl Traffic {
    pub fn new(seed: u64, rates: Rates) -> Traffic {
        let mut r = Rng::new(seed);
        let services = SERVICES
            .iter()
            .map(|name| Service { name, pods: (0..6).map(|_| format!("{name}-{}-{}", r.hex(9).replace('0', "7"), r.alnum(5))).collect() })
            .collect();
        Traffic { r, rates, services }
    }

    /// One export request: a batch of `items` spans or log records from one service, with its
    /// signal.
    pub fn request(&mut self, items: usize) -> (Signal, Vec<u8>) {
        let which = self.r.below(self.services.len() as u64) as usize;
        let pod = self.services[which].pods[self.r.below(6) as usize].clone();
        let service = self.services[which].name;
        let mut resource = Message::new();
        resource
            .string_attribute(1, "service.name", service)
            .string_attribute(1, "service.version", &format!("2.{}.{}", self.r.range(3, 4), self.r.below(3)))
            .string_attribute(1, "service.instance.id", &pod)
            .string_attribute(1, "k8s.pod.name", &pod)
            .string_attribute(1, "k8s.namespace.name", "clinic-prod")
            .string_attribute(1, "host.name", &format!("ip-{}.ec2.internal", self.r.internal_ip().replace('.', "-")))
            .string_attribute(1, "deployment.environment.name", "production");
        let mut scope = Message::new();
        scope.string(1, &format!("com.clinic.{}", service.replace('-', "."))).string(2, "1.4.0");
        if self.r.below(2) == 0 {
            let mut scope_spans = Message::new();
            scope_spans.message(1, &scope);
            let mut n = 0;
            while n < items {
                for span in self.trace(service) {
                    scope_spans.message(2, &span);
                    n += 1;
                }
            }
            let mut rs = Message::new();
            rs.message(1, &resource).message(2, &scope_spans);
            let mut req = Message::new();
            req.message(1, &rs);
            (Signal::Traces, req.into_bytes())
        } else {
            let mut scope_logs = Message::new();
            scope_logs.message(1, &scope);
            for _ in 0..items {
                let record = self.log(service);
                scope_logs.message(2, &record);
            }
            let mut rl = Message::new();
            rl.message(1, &resource).message(2, &scope_logs);
            let mut req = Message::new();
            req.message(1, &rl);
            (Signal::Logs, req.into_bytes())
        }
    }

    fn id(&mut self) -> String {
        let n = self.r.range(5, 9) as usize;
        self.r.digits(n)
    }

    fn path(&mut self, route: &str, phi: Option<&Person>) -> String {
        let mut out = route.to_string();
        while let Some(at) = out.find("{id}") {
            let id = if self.r.chance(0.2) { self.r.uuid() } else { self.id() };
            out.replace_range(at..at + 4, &id);
        }
        if let Some(p) = phi {
            out = format!("/api/v2/patients/search/{}-{}", p.first.to_lowercase(), p.last.to_lowercase());
        }
        out
    }

    /// The spans of one trace through the service.
    fn trace(&mut self, service: &str) -> Vec<Message> {
        let trace_id = self.r.bytes(16);
        let root_id = self.r.bytes(8);
        let start = 1_766_000_000_000_000_000u64 + self.r.below(1u64 << 40);
        let phi = if self.r.chance(self.rates.span_phi) { Some(Person::new(&mut self.r)) } else { None };
        let (method, route) = ROUTES[self.r.below(ROUTES.len() as u64) as usize];
        let failed = self.r.chance(0.04);
        let mut out = Vec::new();

        // The server span.
        let in_path = self.r.chance(0.3);
        let path = self.path(route, phi.as_ref().filter(|_| in_path));
        let status: i64 = if failed { 500 } else { [200, 200, 200, 201, 204, 304, 404][self.r.below(7) as usize] };
        let mut root = Message::new();
        root.bytes(1, &trace_id).bytes(2, &root_id).string(5, &format!("{method} {route}")).varint(6, SERVER).fixed64(7, start).fixed64(8, start + self.r.range(1, 900) * 1_000_000);
        root.string_attribute(9, "http.request.method", method)
            .string_attribute(9, "http.route", route)
            .string_attribute(9, "url.path", &path)
            .string_attribute(9, "url.scheme", "https")
            .int_attribute(9, "http.response.status_code", status)
            .string_attribute(9, "server.address", "api.clinic.example.com")
            .string_attribute(9, "network.protocol.version", "1.1")
            .string_attribute(9, "user_agent.original", self.r.pick(AGENTS))
            .string_attribute(9, "client.address", &self.r.internal_ip())
            .string_attribute(9, "http.request.header.x-request-id", &self.r.uuid());
        if self.r.chance(0.3) {
            let q = match self.r.below(4) {
                0 => format!("page={}&limit={}", self.r.range(1, 40), [20, 50, 100][self.r.below(3) as usize]),
                1 => format!("from=2026-12-{:02}&to=2026-12-{:02}", self.r.range(1, 14), self.r.range(15, 28)),
                2 => format!("status={}&sort=-updated_at", self.r.pick(&["booked", "cancelled", "pending", "final"])),
                _ => format!("provider_id={}&include=slots", self.id()),
            };
            let q = match &phi {
                Some(p) if self.r.chance(0.5) => format!("last_name={}&dob={}", p.last, p.dob(&mut self.r)),
                _ => q,
            };
            root.string_attribute(9, "url.query", &q);
        }
        if self.r.chance(0.5) {
            root.string_attribute(9, "clinic.tenant", &format!("clinic-{:03}", self.r.below(120)));
        }
        if failed {
            let (kind, template) = ERRORS[self.r.below(ERRORS.len() as u64) as usize];
            let message = self.fill(template);
            let mut event = Message::new();
            event
                .fixed64(1, start + 5_000_000)
                .string(2, "exception")
                .string_attribute(3, "exception.type", kind)
                .string_attribute(3, "exception.message", &message)
                .string_attribute(3, "exception.stacktrace", &format!("{kind}: {message}\n{STACK}{})\n", self.r.range(80, 240)));
            root.message(11, &event);
            let mut st = Message::new();
            st.string(2, &message).varint(3, STATUS_ERROR);
            root.message(15, &st);
        }
        out.push(root);

        // Its children.
        for _ in 0..self.r.range(1, 5) {
            let mut span = Message::new();
            let child_start = start + self.r.below(50_000_000);
            span.bytes(1, &trace_id).bytes(2, &self.r.bytes(8)).bytes(4, &root_id).fixed64(7, child_start).fixed64(8, child_start + self.r.range(1, 80) * 1_000_000);
            match self.r.below(6) {
                0 | 1 => self.db_span(&mut span, phi.as_ref()),
                2 => {
                    let key = format!("{}:{}:{}", self.r.pick(&["appt", "slots", "session", "elig", "chart"]), self.id(), self.r.pick(&["v2", "summary", "2026-12-21", "lock"]));
                    span.string(5, self.r.pick(&["GET", "SET", "DEL", "EXPIRE"])).varint(6, CLIENT);
                    span.string_attribute(9, "db.system.name", "redis").string_attribute(9, "db.query.text", &format!("GET {key}")).string_attribute(9, "server.address", "redis-cache.clinic.svc");
                }
                3 => {
                    let queue = self.r.pick(QUEUES);
                    span.string(5, &format!("publish {queue}")).varint(6, PRODUCER);
                    span.string_attribute(9, "messaging.system", "kafka")
                        .string_attribute(9, "messaging.destination.name", queue)
                        .string_attribute(9, "messaging.message.id", &self.r.uuid())
                        .int_attribute(9, "messaging.kafka.offset", self.r.below(1 << 30) as i64);
                }
                4 => {
                    let (svc, m) = *[("ehr.v1.ChartService", "GetChart"), ("billing.v1.Eligibility", "Check"), ("lab.v1.Orders", "Submit"), ("grpc.health.v1.Health", "Check"), ("notify.v1.Sender", "Send")]
                        .get(self.r.below(5) as usize)
                        .unwrap_or(&("x", "y"));
                    span.string(5, &format!("{svc}/{m}")).varint(6, CLIENT);
                    span.string_attribute(9, "rpc.system", "grpc").string_attribute(9, "rpc.service", svc).string_attribute(9, "rpc.method", m).string_attribute(9, "server.address", &format!("{}.clinic.svc", service));
                }
                _ => {
                    let task = self.r.pick(&["render_template", "validate_eligibility", "hl7.parse", "build_fhir_bundle", "compute_slots", "apply_rules", "serialize_response"]);
                    let name = match &phi {
                        Some(p) if self.r.chance(0.3) => format!("{task} for {}", p.name()),
                        _ => task.to_string(),
                    };
                    span.string(5, &name).varint(6, INTERNAL);
                    span.string_attribute(9, "code.function.name", task)
                        .string_attribute(9, "code.file.path", &format!("/app/src/{}/{}.py", service.replace('-', "_"), task))
                        .int_attribute(9, "code.line.number", self.r.range(20, 600) as i64);
                    if self.r.chance(0.3) {
                        span.string_attribute(9, "template.name", self.r.pick(&["discharge_summary.html", "visit_reminder.txt", "lab_report.html", "invoice.pdf"]));
                    }
                }
            }
            out.push(span);
        }
        out
    }

    fn db_span(&mut self, span: &mut Message, phi: Option<&Person>) {
        let table = self.r.pick(TABLES);
        let (op, sql) = match self.r.below(8) {
            0 => ("SELECT", format!("SELECT id, status, starts_at FROM {table} WHERE clinic_id = $1 AND starts_at >= $2 ORDER BY starts_at LIMIT 50")),
            1 => ("SELECT", format!("SELECT * FROM {table} WHERE id = $1")),
            2 => ("UPDATE", format!("UPDATE {table} SET status = $1, updated_at = now() WHERE id = $2")),
            3 => ("INSERT", format!("INSERT INTO {table} (id, payload, created_at) VALUES ($1, $2, now())")),
            4 => ("SELECT", format!("SELECT count(*) FROM {table} WHERE provider_id = {} AND starts_at::date = '2026-12-{:02}'", self.id(), self.r.range(1, 28))),
            5 => ("SELECT", format!("SELECT * FROM {table} WHERE id IN ({}, {}, {})", self.id(), self.id(), self.id())),
            6 => ("DELETE", format!("DELETE FROM {table} WHERE expires_at < '{}'", self.r.timestamp())),
            _ => ("SELECT", format!("SELECT p.id, p.mrn FROM patients p JOIN {table} t ON t.patient_id = p.id WHERE t.id = {}", self.id())),
        };
        let sql = match phi {
            Some(p) if self.r.chance(0.4) => match self.r.below(3) {
                0 => format!("SELECT id FROM patients WHERE last_name = '{}' AND first_name = '{}'", p.last.replace('\'', "''"), p.first),
                1 => format!("SELECT * FROM patients WHERE dob = '{}-{:02}-{:02}' AND last_name ILIKE '{}%'", p.year, p.month, p.day, p.last.get(..3).unwrap_or(p.last)),
                _ => format!("UPDATE patients SET phone = '{}', street = '{}' WHERE id = {}", p.phone, p.street, self.id()),
            },
            _ => sql,
        };
        span.string(5, &format!("{op} {table}")).varint(6, CLIENT);
        span.string_attribute(9, "db.system.name", "postgresql")
            .string_attribute(9, "db.namespace", "clinic")
            .string_attribute(9, "db.operation.name", op)
            .string_attribute(9, "db.collection.name", table)
            .string_attribute(9, "db.query.text", &sql)
            .string_attribute(9, "server.address", "pg-primary.clinic.svc")
            .int_attribute(9, "db.response.returned_rows", self.r.below(60) as i64);
    }

    /// Fills a message template's holes.
    fn fill(&mut self, template: &str) -> String {
        let mut out = template.to_string();
        let holes: &[&str] = &["{ms}", "{s}", "{id}", "{id2}", "{ip}", "{hex}", "{payer}", "{msgid}"];
        for hole in holes {
            while let Some(at) = out.find(hole) {
                let value = match *hole {
                    "{ms}" => self.r.range(1000, 30000).to_string(),
                    "{s}" => format!("{}.{:09}", self.r.range(1, 29), self.r.below(1_000_000_000)),
                    "{ip}" => self.r.internal_ip(),
                    "{hex}" => self.r.hex(12),
                    "{payer}" => self.r.pick(PAYERS).to_string(),
                    "{msgid}" => format!("MSG{}", self.r.digits(10)),
                    _ => self.id(),
                };
                out.replace_range(at..at + hole.len(), &value);
            }
        }
        out
    }

    /// A message with nothing private in it, as `service` logs it.
    fn plain_message(&mut self, service: &str) -> String {
        let r = &mut self.r;
        match r.below(40) {
            0 => format!("request completed status={} duration={} path=/api/v2/appointments/{}", [200, 200, 201, 404][r.below(4) as usize], r.duration(), r.digits(6)),
            1 => format!("GET /api/v2/patients/{}/appointments 200 {}", r.digits(7), r.duration()),
            2 => format!("cache miss for key slots:{}:2026-12-{:02}", r.digits(5), r.range(1, 28)),
            3 => format!("scheduled job reminder-dispatch finished: sent={} failed={} skipped={} duration={}", r.below(400), r.below(5), r.below(30), r.duration()),
            4 => format!("user {} authenticated via oidc in {}", r.hex(24), r.duration()),
            5 => format!("retrying HL7 message MSG{} (attempt {}/5) after {}", r.digits(10), r.range(1, 4), r.duration()),
            6 => format!("slow query took {}ms on table {}", r.range(500, 9000), r.pick(TABLES)),
            7 => format!("Processing claim CLM-2026-{:08} for payer {}", r.below(100_000_000), r.pick(PAYERS)),
            8 => format!("claim CLM-2026-{:08} accepted by clearinghouse, control number {}", r.below(100_000_000), r.digits(9)),
            9 => format!("consumer group {} lag={} partition={} offset={}", r.pick(QUEUES), r.below(5000), r.below(12), r.below(1 << 30)),
            10 => format!("appointment {} rescheduled from 2026-12-{:02} 09:{:02} to 2026-12-{:02} 14:{:02}", r.digits(7), r.range(1, 28), r.below(60), r.range(1, 28), r.below(60)),
            11 => format!("lab order ACC26-{} status changed: pending -> resulted ({} analytes)", r.digits(6), r.range(1, 40)),
            12 => format!("connection pool stats: active={} idle={} waiting={} max=50", r.below(50), r.below(20), r.below(10)),
            13 => format!("Refreshed JWKS from https://auth.clinic.example.com/.well-known/jwks.json ({} keys) in {}", r.range(2, 5), r.duration()),
            14 => format!("rate limit exceeded for client {} on /api/v2/claims (limit 600/min)", r.hex(16)),
            15 => format!("upstream fhir-adapter responded 503, circuit breaker half-open, next attempt in {}s", r.range(1, 30)),
            16 => format!("prescription RX{} refill request queued for pharmacy NCPDP {}", r.digits(9), r.digits(7)),
            17 => format!("eligibility check for member {} with payer {} returned active coverage", r.alnum(11).to_uppercase(), r.pick(PAYERS)),
            18 => format!("websocket session {} closed by client, code=1001 after {}", r.uuid(), r.duration()),
            19 => format!("GC pause young generation {} heap {}MB -> {}MB", r.duration(), r.range(800, 3000), r.range(200, 800)),
            20 => format!("feature flag new-scheduling-ui evaluated to {} for tenant clinic-{:03}", r.pick(&["true", "false"]), r.below(120)),
            21 => format!("sent {} reminder SMS via provider twilio-{}, {} delivered, {} queued", r.range(1, 300), r.pick(&["us1", "us2"]), r.below(300), r.below(20)),
            22 => format!("token refresh for session {} succeeded, expires at {}", r.hex(32), r.timestamp()),
            23 => format!("imported {} observations from interface engine batch {}", r.range(1, 5000), r.uuid()),
            24 => format!("Started {} in {} seconds (process running for {})", service, r.range(3, 40), r.range(4, 60)),
            25 => format!("health check ok: db={} redis={} kafka={}", r.duration(), r.duration(), r.duration()),
            26 => format!("validation failed for appointment {}: field 'reason_code' must be one of [routine, followup, urgent]", r.digits(7)),
            27 => format!("ERROR could not acquire lock on encounter {} within {}", r.digits(8), r.duration()),
            28 => format!("exported {} rows to s3://clinic-exports/{}/part-{:05}.parquet", r.range(10, 100000), r.timestamp().get(..10).unwrap_or(""), r.below(100)),
            29 => format!("certificate for api.clinic.example.com expires in {} days", r.range(5, 90)),
            30 => format!("FHIR search Observation?patient={}&code=4548-4 returned {} entries", r.digits(7), r.below(40)),
            31 => format!("Provider {} schedule regenerated: {} open slots for week 2026-W{}", r.digits(10), r.range(0, 80), r.range(45, 52)),
            32 => format!("insurance card OCR confidence {}.{:02} below threshold 0.85, routing to manual review queue", r.below(1), r.below(100)),
            33 => format!("{} {} {} {} - {}", r.internal_ip(), r.pick(&["GET", "POST"]), r.pick(&["/healthz", "/readyz", "/metrics"]), 200, r.duration()),
            34 => format!("message {} delivered to notifications.outbound in {}", r.uuid(), r.duration()),
            35 => format!("batch {} committed: {} inserted, {} updated, {} unchanged", r.digits(6), r.below(500), r.below(500), r.below(5000)),
            36 => format!("worker pool-{}-thread-{} picked up task {}", r.range(1, 8), r.range(1, 32), r.uuid()),
            37 => format!("denied access to encounter {} for role front_desk: missing scope encounters:read", r.digits(8)),
            38 => format!("DICOM study {}.{}.{} stored, {} instances, {} MB", r.digits(4), r.digits(6), r.digits(8), r.range(1, 900), r.range(1, 2000)),
            _ => format!("translated {} codes from ICD-10 to SNOMED CT in {}", r.range(1, 80), r.duration()),
        }
    }

    /// A message with a person's details in it, logged by accident.
    fn phi_message(&mut self) -> String {
        let p = Person::new(&mut self.r);
        let dob = p.dob(&mut self.r);
        let r = &mut self.r;
        match r.below(16) {
            0 => format!("appointment reminder sent to {} at {}", p.name(), p.phone),
            1 => format!("patient {} checked in at front desk {} for {}", p.name(), r.range(1, 6), r.pick(&["annual physical", "follow-up", "lab draw", "telehealth"])),
            2 => format!("chart opened for {}, {} (DOB {}) by user {}", p.last, p.first, dob, r.hex(8)),
            3 => format!("failed to match insurance for {} {}: member id {} not found", p.first, p.last, r.alnum(11).to_uppercase()),
            4 => format!("sending portal invite to {}", p.email),
            5 => format!("Dr. {} signed order ORD-{} for patient {}", p.last, r.hex(6).to_uppercase(), r.digits(7)),
            6 => format!("address updated for patient {}: {}, {}", r.digits(7), p.street, p.city),
            7 => format!("duplicate patient suspected: {} born {} matches MRN {}", p.name(), dob, p.mrn),
            8 => format!("SMS to {} failed: carrier rejected", p.phone),
            9 => format!("{} missed appointment {} on 2026-12-{:02}, no-show fee applied", p.name(), r.digits(7), r.range(1, 28)),
            10 => format!("refill approved by {} {} for {}", p.first, p.last, r.pick(&["lisinopril 10 mg", "metformin 500 mg", "atorvastatin 20 mg"])),
            11 => format!("emergency contact for {}: {} {}, phone {}", r.digits(7), p.first, p.last, p.phone),
            12 => format!("lab result critical for {} (DOB {}): potassium 6.8 mmol/L, notify provider", p.name(), dob),
            13 => format!("new patient registration: {} {}, {}, {}", p.first, p.last, p.street, p.city),
            14 => format!("Hi {}, your visit on December {} is confirmed. Reply STOP to opt out.", p.first, r.range(1, 28)),
            _ => format!("user {} changed password", p.email),
        }
    }

    /// One log record.
    fn log(&mut self, service: &str) -> Message {
        let phi = self.r.chance(self.rates.log_phi);
        let message = if phi { self.phi_message() } else { self.plain_message(service) };
        let level = if phi { "INFO" } else { self.r.pick(&["INFO", "INFO", "INFO", "INFO", "DEBUG", "WARN", "ERROR"]) };
        let severity = match level {
            "DEBUG" => 5,
            "INFO" => 9,
            "WARN" => 13,
            _ => 17,
        };
        let at = 1_766_000_000_000_000_000u64 + self.r.below(1u64 << 40);
        let mut record = Message::new();
        record.fixed64(1, at).varint(2, severity).string(3, level);
        // A third of services log structured JSON, which qedact takes apart.
        if self.r.chance(0.3) {
            let mut body = String::from("{\"level\":\"");
            body.push_str(&level.to_lowercase());
            body.push_str("\",\"ts\":\"");
            body.push_str(&self.r.timestamp());
            body.push_str("\",\"msg\":");
            json::write_string(&mut body, &message);
            body.push_str(&format!(",\"request_id\":\"{}\",\"caller\":\"{}/handler.go:{}\"}}", self.r.uuid(), service, self.r.range(30, 400)));
            record.message(5, &s(&body));
        } else {
            record.message(5, &s(&message));
        }
        if self.r.chance(0.6) {
            record.bytes(9, &self.r.bytes(16)).bytes(10, &self.r.bytes(8));
        }
        record.string_attribute(6, "thread.name", &format!("pool-{}-thread-{}", self.r.range(1, 8), self.r.range(1, 32)));
        record.string_attribute(6, "code.namespace", &format!("com.clinic.{}.{}", service.replace('-', "."), self.r.pick(&["Handler", "Worker", "Repository", "Client", "Job"])));
        if self.r.chance(0.5) {
            record.string_attribute(6, "request.id", &self.r.uuid());
        }
        if self.r.chance(0.3) {
            record.string_attribute(6, "tenant.id", &format!("clinic-{:03}", self.r.below(120)));
        }
        if self.r.chance(0.1) {
            let tags = [s(self.r.pick(&["scheduling", "billing", "labs"])), s(self.r.pick(&["v2", "beta"]))];
            record.message(6, &kv("tags", &array(&tags)));
        }
        record
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_otlp() {
        let mut t = Traffic::new(1, DEFAULT_RATES);
        for _ in 0..20 {
            let (_, body) = t.request(20);
            assert!(body.len() > 100);
        }
    }

    #[test]
    fn the_generator_is_seeded() {
        let a: Vec<u64> = { let mut r = Rng::new(7); (0..4).map(|_| r.next()).collect() };
        let b: Vec<u64> = { let mut r = Rng::new(7); (0..4).map(|_| r.next()).collect() };
        assert_eq!(a, b);
    }
}
