use otlp::{Message, Signal};
use random::SplitMix64;
use synth::telemetry::{array_value, key_value, severity, span_kind, status_code, string_value};

const TIMESTAMPS_START_NANOS: u64 = 1_766_000_000_000_000_000;
const PODS_PER_SERVICE: u64 = 6;

pub fn seeded_random(seed: u64) -> SplitMix64 {
    SplitMix64::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(0x2545_F491_4F6C_DD1D))
}

fn uuid(random: &mut SplitMix64) -> String {
    format!(
        "{}-{}-4{}-{}{}-{}",
        random.hex_digits(8),
        random.hex_digits(4),
        random.hex_digits(3),
        random.pick(&["8", "9", "a", "b"]),
        random.hex_digits(3),
        random.hex_digits(12)
    )
}

fn duration(random: &mut SplitMix64) -> String {
    match random.below(5) {
        0 => format!("{}ms", random.between(1, 900)),
        1 => format!("{}.{}ms", random.between(0, 300), random.below(10)),
        2 => format!("{}.{:03}s", random.between(0, 12), random.below(1000)),
        3 => format!("{}µs", random.between(80, 9999)),
        _ => format!("{}ms", random.between(1, 60)),
    }
}

fn late_2026_timestamp(random: &mut SplitMix64) -> String {
    format!(
        "2026-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        random.between(11, 12),
        random.between(1, 28),
        random.below(24),
        random.below(60),
        random.below(60),
        random.below(1000)
    )
}

fn internal_ip(random: &mut SplitMix64) -> String {
    format!("10.{}.{}.{}", random.below(8), random.below(256), random.between(2, 254))
}

const FIRST_NAMES: &[&str] = &[
    "Elena", "Marcus", "Fatima", "Wei", "Olga", "Rahul", "Siobhan", "Tobias", "Aaliyah", "Diego", "Hana", "Kofi", "Margarethe",
    "Ibrahim", "Lucia", "Bjorn", "Ngozi", "Pavel", "Rosalind", "Tariq", "Ximena", "Dmitri", "Esther", "Joaquin", "Keiko",
    "Lorenzo", "Mireille", "Obinna", "Saoirse", "Thanh", "Gwendolyn", "Hamza", "Ines", "Jasper", "Lakshmi", "Malik", "Noor",
    "Oskar", "Paloma", "Rhys", "Svetlana", "Teodora", "Umar", "Vivienne", "Wendell", "Yara", "Zoltan", "Agnieszka", "Bongani",
    "Clementine", "Desmond", "Eilidh", "Florian", "Grace", "Harold", "Isabel", "James", "Kathleen", "Linda", "Michael", "Nancy",
    "Patricia", "Robert", "Susan", "Thomas", "Victor", "William",
];
const LAST_NAMES: &[&str] = &[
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

const SERVICES: &[&str] = &[
    "api-gateway", "scheduling-svc", "ehr-core", "billing-svc", "lab-integration", "pharmacy-svc", "notify-svc", "auth-svc", "fhir-adapter",
    "imaging-svc",
];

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

const USER_AGENTS: &[&str] = &[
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

const EXCEPTIONS: &[(&str, &str)] = &[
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

const JAVA_STACK_TRACE_PREFIX: &str = "\tat java.base/sun.nio.ch.NioSocketImpl.timedRead(NioSocketImpl.java:288)
\tat java.base/sun.nio.ch.NioSocketImpl.implRead(NioSocketImpl.java:314)
\tat java.base/java.net.Socket$SocketInputStream.read(Socket.java:1099)
\tat org.postgresql.core.VisibleBufferedInputStream.readMore(VisibleBufferedInputStream.java:161)
\tat org.postgresql.core.PGStream.receiveChar(PGStream.java:467)
\tat org.postgresql.core.v3.QueryExecutorImpl.processResults(QueryExecutorImpl.java:2155)
\tat com.zaxxer.hikari.pool.ProxyPreparedStatement.executeQuery(ProxyPreparedStatement.java:52)
\tat com.clinic.scheduling.repo.SlotRepository.findOpenSlots(SlotRepository.java:";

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
    pub medical_record_number: String,
}

impl Person {
    pub fn new(random: &mut SplitMix64) -> Person {
        let first = *random.pick(FIRST_NAMES);
        let last = *random.pick(LAST_NAMES);
        let email = format!(
            "{}.{}{}@{}",
            first.to_lowercase(),
            last.to_lowercase().replace('\'', ""),
            random.below(100),
            random.pick(&["example.com", "example.net", "example.org"])
        );
        Person {
            first,
            last,
            year: random.between(1938, 2019),
            month: random.between(1, 12),
            day: random.between(1, 28),
            phone: format!("({}) 555-01{:02}", random.between(201, 989), random.below(100)),
            email,
            street: format!("{} {}", random.between(10, 9899), random.pick(STREETS)),
            city: *random.pick(CITIES),
            medical_record_number: random.number(8),
        }
    }

    pub fn full_name(&self) -> String {
        format!("{} {}", self.first, self.last)
    }

    pub fn birth_date_in_some_format(&self, random: &mut SplitMix64) -> String {
        match random.below(3) {
            0 => format!("{}-{:02}-{:02}", self.year, self.month, self.day),
            1 => format!("{:02}/{:02}/{}", self.month, self.day, self.year),
            _ => format!("{} {}, {}", MONTHS[(self.month - 1) as usize], self.day, self.year),
        }
    }
}

#[derive(Clone, Copy)]
pub struct PhiRates {
    pub log_message_share: f64,
    pub trace_share: f64,
}

pub const DEFAULT_PHI_RATES: PhiRates = PhiRates { log_message_share: 0.03, trace_share: 0.01 };

struct Service {
    name: &'static str,
    pods: Vec<String>,
}

pub struct Traffic {
    random: SplitMix64,
    phi_rates: PhiRates,
    services: Vec<Service>,
}

impl Traffic {
    pub fn new(seed: u64, phi_rates: PhiRates) -> Traffic {
        let mut random = seeded_random(seed);
        let services = SERVICES
            .iter()
            .map(|name| Service {
                name,
                pods: (0..PODS_PER_SERVICE)
                    .map(|_| format!("{name}-{}-{}", random.hex_digits(9).replace('0', "7"), random.lowercase_alphanumerics(5)))
                    .collect(),
            })
            .collect();
        Traffic { random, phi_rates, services }
    }

    pub fn request(&mut self, items: usize) -> (Signal, Vec<u8>) {
        let service_index = self.random.below(self.services.len() as u64) as usize;
        let pod = self.services[service_index].pods[self.random.below(PODS_PER_SERVICE) as usize].clone();
        let service = self.services[service_index].name;
        let mut resource = Message::new();
        resource
            .string_attribute(1, "service.name", service)
            .string_attribute(1, "service.version", &format!("2.{}.{}", self.random.between(3, 4), self.random.below(3)))
            .string_attribute(1, "service.instance.id", &pod)
            .string_attribute(1, "k8s.pod.name", &pod)
            .string_attribute(1, "k8s.namespace.name", "clinic-prod")
            .string_attribute(1, "host.name", &format!("ip-{}.ec2.internal", internal_ip(&mut self.random).replace('.', "-")))
            .string_attribute(1, "deployment.environment.name", "production");
        let mut scope = Message::new();
        scope.string(1, &format!("com.clinic.{}", service.replace('-', "."))).string(2, "1.4.0");
        let sends_traces = self.random.below(2) == 0;
        let mut scoped_items = Message::new();
        scoped_items.message(1, &scope);
        if sends_traces {
            let mut spans = 0;
            while spans < items {
                for span in self.trace(service) {
                    scoped_items.message(2, &span);
                    spans += 1;
                }
            }
        } else {
            for _ in 0..items {
                let record = self.log_record(service);
                scoped_items.message(2, &record);
            }
        }
        let mut resource_items = Message::new();
        resource_items.message(1, &resource).message(2, &scoped_items);
        let mut request = Message::new();
        request.message(1, &resource_items);
        (if sends_traces { Signal::Traces } else { Signal::Logs }, request.into_bytes())
    }

    fn id(&mut self) -> String {
        let digit_count = self.random.between(5, 9) as usize;
        self.random.number(digit_count)
    }

    fn concrete_path(&mut self, route: &str, person_in_path: Option<&Person>) -> String {
        let mut path = route.to_string();
        while let Some(at) = path.find("{id}") {
            let id = if self.random.chance(0.2) { uuid(&mut self.random) } else { self.id() };
            path.replace_range(at..at + "{id}".len(), &id);
        }
        if let Some(person) = person_in_path {
            path = format!("/api/v2/patients/search/{}-{}", person.first.to_lowercase(), person.last.to_lowercase());
        }
        path
    }

    fn trace(&mut self, service: &str) -> Vec<Message> {
        let trace_id = self.random.bytes(16);
        let root_id = self.random.bytes(8);
        let start = TIMESTAMPS_START_NANOS + self.random.below(1u64 << 40);
        let person = if self.random.chance(self.phi_rates.trace_share) { Some(Person::new(&mut self.random)) } else { None };
        let (method, route) = *self.random.pick(ROUTES);
        let failed = self.random.chance(0.04);
        let mut spans = vec![self.server_span(&trace_id, &root_id, start, method, route, person.as_ref(), failed)];
        for _ in 0..self.random.between(1, 5) {
            spans.push(self.child_span(&trace_id, &root_id, start, service, person.as_ref()));
        }
        spans
    }

    fn server_span(&mut self, trace_id: &[u8], root_id: &[u8], start: u64, method: &str, route: &str, person: Option<&Person>, failed: bool) -> Message {
        let person_in_path = self.random.chance(0.3);
        let path = self.concrete_path(route, person.filter(|_| person_in_path));
        let status: i64 = if failed { 500 } else { *self.random.pick(&[200, 200, 200, 201, 204, 304, 404]) };
        let mut root = Message::new();
        root.bytes(1, trace_id)
            .bytes(2, root_id)
            .string(5, &format!("{method} {route}"))
            .varint(6, span_kind::SERVER)
            .fixed64(7, start)
            .fixed64(8, start + self.random.between(1, 900) * 1_000_000);
        root.string_attribute(9, "http.request.method", method)
            .string_attribute(9, "http.route", route)
            .string_attribute(9, "url.path", &path)
            .string_attribute(9, "url.scheme", "https")
            .int_attribute(9, "http.response.status_code", status)
            .string_attribute(9, "server.address", "api.clinic.example.com")
            .string_attribute(9, "network.protocol.version", "1.1")
            .string_attribute(9, "user_agent.original", self.random.pick(USER_AGENTS))
            .string_attribute(9, "client.address", &internal_ip(&mut self.random))
            .string_attribute(9, "http.request.header.x-request-id", &uuid(&mut self.random));
        if self.random.chance(0.3) {
            let query = self.url_query(person);
            root.string_attribute(9, "url.query", &query);
        }
        if self.random.chance(0.5) {
            root.string_attribute(9, "clinic.tenant", &format!("clinic-{:03}", self.random.below(120)));
        }
        if failed {
            let (kind, template) = *self.random.pick(EXCEPTIONS);
            let message = self.fill_template(template);
            let stack_trace = format!("{kind}: {message}\n{JAVA_STACK_TRACE_PREFIX}{})\n", self.random.between(80, 240));
            let mut event = Message::new();
            event
                .fixed64(1, start + 5_000_000)
                .string(2, "exception")
                .string_attribute(3, "exception.type", kind)
                .string_attribute(3, "exception.message", &message)
                .string_attribute(3, "exception.stacktrace", &stack_trace);
            root.message(11, &event);
            let mut status = Message::new();
            status.string(2, &message).varint(3, status_code::ERROR);
            root.message(15, &status);
        }
        root
    }

    fn url_query(&mut self, person: Option<&Person>) -> String {
        let query = match self.random.below(4) {
            0 => format!("page={}&limit={}", self.random.between(1, 40), self.random.pick(&[20, 50, 100])),
            1 => format!("from=2026-12-{:02}&to=2026-12-{:02}", self.random.between(1, 14), self.random.between(15, 28)),
            2 => format!("status={}&sort=-updated_at", self.random.pick(&["booked", "cancelled", "pending", "final"])),
            _ => format!("provider_id={}&include=slots", self.id()),
        };
        match person {
            Some(person) if self.random.chance(0.5) => format!("last_name={}&dob={}", person.last, person.birth_date_in_some_format(&mut self.random)),
            _ => query,
        }
    }

    fn child_span(&mut self, trace_id: &[u8], root_id: &[u8], root_start: u64, service: &str, person: Option<&Person>) -> Message {
        let mut span = Message::new();
        let start = root_start + self.random.below(50_000_000);
        span.bytes(1, trace_id)
            .bytes(2, &self.random.bytes(8))
            .bytes(4, root_id)
            .fixed64(7, start)
            .fixed64(8, start + self.random.between(1, 80) * 1_000_000);
        match self.random.below(6) {
            0 | 1 => self.describe_database_span(&mut span, person),
            2 => self.describe_cache_span(&mut span),
            3 => self.describe_queue_span(&mut span),
            4 => self.describe_rpc_span(&mut span, service),
            _ => self.describe_internal_span(&mut span, service, person),
        }
        span
    }

    fn describe_cache_span(&mut self, span: &mut Message) {
        let key = format!(
            "{}:{}:{}",
            self.random.pick(&["appt", "slots", "session", "elig", "chart"]),
            self.id(),
            self.random.pick(&["v2", "summary", "2026-12-21", "lock"])
        );
        span.string(5, self.random.pick(&["GET", "SET", "DEL", "EXPIRE"])).varint(6, span_kind::CLIENT);
        span.string_attribute(9, "db.system.name", "redis")
            .string_attribute(9, "db.query.text", &format!("GET {key}"))
            .string_attribute(9, "server.address", "redis-cache.clinic.svc");
    }

    fn describe_queue_span(&mut self, span: &mut Message) {
        let queue = *self.random.pick(QUEUES);
        span.string(5, &format!("publish {queue}")).varint(6, span_kind::PRODUCER);
        span.string_attribute(9, "messaging.system", "kafka")
            .string_attribute(9, "messaging.destination.name", queue)
            .string_attribute(9, "messaging.message.id", &uuid(&mut self.random))
            .int_attribute(9, "messaging.kafka.offset", self.random.below(1 << 30) as i64);
    }

    fn describe_rpc_span(&mut self, span: &mut Message, service: &str) {
        let (rpc_service, rpc_method) = *self.random.pick(&[
            ("ehr.v1.ChartService", "GetChart"),
            ("billing.v1.Eligibility", "Check"),
            ("lab.v1.Orders", "Submit"),
            ("grpc.health.v1.Health", "Check"),
            ("notify.v1.Sender", "Send"),
        ]);
        span.string(5, &format!("{rpc_service}/{rpc_method}")).varint(6, span_kind::CLIENT);
        span.string_attribute(9, "rpc.system", "grpc")
            .string_attribute(9, "rpc.service", rpc_service)
            .string_attribute(9, "rpc.method", rpc_method)
            .string_attribute(9, "server.address", &format!("{service}.clinic.svc"));
    }

    fn describe_internal_span(&mut self, span: &mut Message, service: &str, person: Option<&Person>) {
        let task = *self.random.pick(&[
            "render_template",
            "validate_eligibility",
            "hl7.parse",
            "build_fhir_bundle",
            "compute_slots",
            "apply_rules",
            "serialize_response",
        ]);
        let name = match person {
            Some(person) if self.random.chance(0.3) => format!("{task} for {}", person.full_name()),
            _ => task.to_string(),
        };
        span.string(5, &name).varint(6, span_kind::INTERNAL);
        span.string_attribute(9, "code.function.name", task)
            .string_attribute(9, "code.file.path", &format!("/app/src/{}/{}.py", service.replace('-', "_"), task))
            .int_attribute(9, "code.line.number", self.random.between(20, 600) as i64);
        if self.random.chance(0.3) {
            span.string_attribute(
                9,
                "template.name",
                self.random.pick(&["discharge_summary.html", "visit_reminder.txt", "lab_report.html", "invoice.pdf"]),
            );
        }
    }

    fn describe_database_span(&mut self, span: &mut Message, person: Option<&Person>) {
        let table = *self.random.pick(TABLES);
        let (operation, query) = match self.random.below(8) {
            0 => ("SELECT", format!("SELECT id, status, starts_at FROM {table} WHERE clinic_id = $1 AND starts_at >= $2 ORDER BY starts_at LIMIT 50")),
            1 => ("SELECT", format!("SELECT * FROM {table} WHERE id = $1")),
            2 => ("UPDATE", format!("UPDATE {table} SET status = $1, updated_at = now() WHERE id = $2")),
            3 => ("INSERT", format!("INSERT INTO {table} (id, payload, created_at) VALUES ($1, $2, now())")),
            4 => (
                "SELECT",
                format!("SELECT count(*) FROM {table} WHERE provider_id = {} AND starts_at::date = '2026-12-{:02}'", self.id(), self.random.between(1, 28)),
            ),
            5 => ("SELECT", format!("SELECT * FROM {table} WHERE id IN ({}, {}, {})", self.id(), self.id(), self.id())),
            6 => ("DELETE", format!("DELETE FROM {table} WHERE expires_at < '{}'", late_2026_timestamp(&mut self.random))),
            _ => ("SELECT", format!("SELECT p.id, p.mrn FROM patients p JOIN {table} t ON t.patient_id = p.id WHERE t.id = {}", self.id())),
        };
        let query = match person {
            Some(person) if self.random.chance(0.4) => match self.random.below(3) {
                0 => format!("SELECT id FROM patients WHERE last_name = '{}' AND first_name = '{}'", person.last.replace('\'', "''"), person.first),
                1 => format!(
                    "SELECT * FROM patients WHERE dob = '{}-{:02}-{:02}' AND last_name ILIKE '{}%'",
                    person.year,
                    person.month,
                    person.day,
                    person.last.get(..3).unwrap_or(person.last)
                ),
                _ => format!("UPDATE patients SET phone = '{}', street = '{}' WHERE id = {}", person.phone, person.street, self.id()),
            },
            _ => query,
        };
        span.string(5, &format!("{operation} {table}")).varint(6, span_kind::CLIENT);
        span.string_attribute(9, "db.system.name", "postgresql")
            .string_attribute(9, "db.namespace", "clinic")
            .string_attribute(9, "db.operation.name", operation)
            .string_attribute(9, "db.collection.name", table)
            .string_attribute(9, "db.query.text", &query)
            .string_attribute(9, "server.address", "pg-primary.clinic.svc")
            .int_attribute(9, "db.response.returned_rows", self.random.below(60) as i64);
    }

    fn fill_template(&mut self, template: &str) -> String {
        const HOLES: [&str; 8] = ["{ms}", "{s}", "{id}", "{id2}", "{ip}", "{hex}", "{payer}", "{msgid}"];
        let mut filled = template.to_string();
        for hole in HOLES {
            while let Some(at) = filled.find(hole) {
                let value = match hole {
                    "{ms}" => self.random.between(1000, 30000).to_string(),
                    "{s}" => format!("{}.{:09}", self.random.between(1, 29), self.random.below(1_000_000_000)),
                    "{ip}" => internal_ip(&mut self.random),
                    "{hex}" => self.random.hex_digits(12),
                    "{payer}" => self.random.pick(PAYERS).to_string(),
                    "{msgid}" => format!("MSG{}", self.random.number(10)),
                    _ => self.id(),
                };
                filled.replace_range(at..at + hole.len(), &value);
            }
        }
        filled
    }

    fn message_without_phi(&mut self, service: &str) -> String {
        let random = &mut self.random;
        match random.below(40) {
            0 => format!("request completed status={} duration={} path=/api/v2/appointments/{}", random.pick(&[200, 200, 201, 404]), duration(random), random.number(6)),
            1 => format!("GET /api/v2/patients/{}/appointments 200 {}", random.number(7), duration(random)),
            2 => format!("cache miss for key slots:{}:2026-12-{:02}", random.number(5), random.between(1, 28)),
            3 => format!(
                "scheduled job reminder-dispatch finished: sent={} failed={} skipped={} duration={}",
                random.below(400),
                random.below(5),
                random.below(30),
                duration(random)
            ),
            4 => format!("user {} authenticated via oidc in {}", random.hex_digits(24), duration(random)),
            5 => format!("retrying HL7 message MSG{} (attempt {}/5) after {}", random.number(10), random.between(1, 4), duration(random)),
            6 => format!("slow query took {}ms on table {}", random.between(500, 9000), random.pick(TABLES)),
            7 => format!("Processing claim CLM-2026-{:08} for payer {}", random.below(100_000_000), random.pick(PAYERS)),
            8 => format!("claim CLM-2026-{:08} accepted by clearinghouse, control number {}", random.below(100_000_000), random.number(9)),
            9 => format!("consumer group {} lag={} partition={} offset={}", random.pick(QUEUES), random.below(5000), random.below(12), random.below(1 << 30)),
            10 => format!(
                "appointment {} rescheduled from 2026-12-{:02} 09:{:02} to 2026-12-{:02} 14:{:02}",
                random.number(7),
                random.between(1, 28),
                random.below(60),
                random.between(1, 28),
                random.below(60)
            ),
            11 => format!("lab order ACC26-{} status changed: pending -> resulted ({} analytes)", random.number(6), random.between(1, 40)),
            12 => format!("connection pool stats: active={} idle={} waiting={} max=50", random.below(50), random.below(20), random.below(10)),
            13 => format!("Refreshed JWKS from https://auth.clinic.example.com/.well-known/jwks.json ({} keys) in {}", random.between(2, 5), duration(random)),
            14 => format!("rate limit exceeded for client {} on /api/v2/claims (limit 600/min)", random.hex_digits(16)),
            15 => format!("upstream fhir-adapter responded 503, circuit breaker half-open, next attempt in {}s", random.between(1, 30)),
            16 => format!("prescription RX{} refill request queued for pharmacy NCPDP {}", random.number(9), random.number(7)),
            17 => format!("eligibility check for member {} with payer {} returned active coverage", random.lowercase_alphanumerics(11).to_uppercase(), random.pick(PAYERS)),
            18 => format!("websocket session {} closed by client, code=1001 after {}", uuid(random), duration(random)),
            19 => format!("GC pause young generation {} heap {}MB -> {}MB", duration(random), random.between(800, 3000), random.between(200, 800)),
            20 => format!("feature flag new-scheduling-ui evaluated to {} for tenant clinic-{:03}", random.pick(&["true", "false"]), random.below(120)),
            21 => format!(
                "sent {} reminder SMS via provider twilio-{}, {} delivered, {} queued",
                random.between(1, 300),
                random.pick(&["us1", "us2"]),
                random.below(300),
                random.below(20)
            ),
            22 => format!("token refresh for session {} succeeded, expires at {}", random.hex_digits(32), late_2026_timestamp(random)),
            23 => format!("imported {} observations from interface engine batch {}", random.between(1, 5000), uuid(random)),
            24 => format!("Started {} in {} seconds (process running for {})", service, random.between(3, 40), random.between(4, 60)),
            25 => format!("health check ok: db={} redis={} kafka={}", duration(random), duration(random), duration(random)),
            26 => format!("validation failed for appointment {}: field 'reason_code' must be one of [routine, followup, urgent]", random.number(7)),
            27 => format!("ERROR could not acquire lock on encounter {} within {}", random.number(8), duration(random)),
            28 => format!(
                "exported {} rows to s3://clinic-exports/{}/part-{:05}.parquet",
                random.between(10, 100000),
                late_2026_timestamp(random).get(..10).unwrap_or(""),
                random.below(100)
            ),
            29 => format!("certificate for api.clinic.example.com expires in {} days", random.between(5, 90)),
            30 => format!("FHIR search Observation?patient={}&code=4548-4 returned {} entries", random.number(7), random.below(40)),
            31 => format!("Provider {} schedule regenerated: {} open slots for week 2026-W{}", random.number(10), random.between(0, 80), random.between(45, 52)),
            32 => format!("insurance card OCR confidence {}.{:02} below threshold 0.85, routing to manual review queue", random.below(1), random.below(100)),
            33 => format!(
                "{} {} {} {} - {}",
                internal_ip(random),
                random.pick(&["GET", "POST"]),
                random.pick(&["/healthz", "/readyz", "/metrics"]),
                200,
                duration(random)
            ),
            34 => format!("message {} delivered to notifications.outbound in {}", uuid(random), duration(random)),
            35 => format!("batch {} committed: {} inserted, {} updated, {} unchanged", random.number(6), random.below(500), random.below(500), random.below(5000)),
            36 => format!("worker pool-{}-thread-{} picked up task {}", random.between(1, 8), random.between(1, 32), uuid(random)),
            37 => format!("denied access to encounter {} for role front_desk: missing scope encounters:read", random.number(8)),
            38 => format!(
                "DICOM study {}.{}.{} stored, {} instances, {} MB",
                random.number(4),
                random.number(6),
                random.number(8),
                random.between(1, 900),
                random.between(1, 2000)
            ),
            _ => format!("translated {} codes from ICD-10 to SNOMED CT in {}", random.between(1, 80), duration(random)),
        }
    }

    fn message_with_phi(&mut self) -> String {
        let person = Person::new(&mut self.random);
        let birth_date = person.birth_date_in_some_format(&mut self.random);
        let name = person.full_name();
        let random = &mut self.random;
        match random.below(16) {
            0 => format!("appointment reminder sent to {name} at {}", person.phone),
            1 => format!(
                "patient {name} checked in at front desk {} for {}",
                random.between(1, 6),
                random.pick(&["annual physical", "follow-up", "lab draw", "telehealth"])
            ),
            2 => format!("chart opened for {}, {} (DOB {birth_date}) by user {}", person.last, person.first, random.hex_digits(8)),
            3 => format!("failed to match insurance for {} {}: member id {} not found", person.first, person.last, random.lowercase_alphanumerics(11).to_uppercase()),
            4 => format!("sending portal invite to {}", person.email),
            5 => format!("Dr. {} signed order ORD-{} for patient {}", person.last, random.hex_digits(6).to_uppercase(), random.number(7)),
            6 => format!("address updated for patient {}: {}, {}", random.number(7), person.street, person.city),
            7 => format!("duplicate patient suspected: {name} born {birth_date} matches MRN {}", person.medical_record_number),
            8 => format!("SMS to {} failed: carrier rejected", person.phone),
            9 => format!("{name} missed appointment {} on 2026-12-{:02}, no-show fee applied", random.number(7), random.between(1, 28)),
            10 => format!(
                "refill approved by {} {} for {}",
                person.first,
                person.last,
                random.pick(&["lisinopril 10 mg", "metformin 500 mg", "atorvastatin 20 mg"])
            ),
            11 => format!("emergency contact for {}: {} {}, phone {}", random.number(7), person.first, person.last, person.phone),
            12 => format!("lab result critical for {name} (DOB {birth_date}): potassium 6.8 mmol/L, notify provider"),
            13 => format!("new patient registration: {} {}, {}, {}", person.first, person.last, person.street, person.city),
            14 => format!("Hi {}, your visit on December {} is confirmed. Reply STOP to opt out.", person.first, random.between(1, 28)),
            _ => format!("user {} changed password", person.email),
        }
    }

    fn structured_json_body(&mut self, level: &str, message: &str, service: &str) -> String {
        let mut body = String::from("{\"level\":\"");
        body.push_str(&level.to_lowercase());
        body.push_str("\",\"ts\":\"");
        body.push_str(&late_2026_timestamp(&mut self.random));
        body.push_str("\",\"msg\":");
        json::write_string(&mut body, message);
        body.push_str(&format!(
            ",\"request_id\":\"{}\",\"caller\":\"{}/handler.go:{}\"}}",
            uuid(&mut self.random),
            service,
            self.random.between(30, 400)
        ));
        body
    }

    fn log_record(&mut self, service: &str) -> Message {
        let has_phi = self.random.chance(self.phi_rates.log_message_share);
        let message = if has_phi { self.message_with_phi() } else { self.message_without_phi(service) };
        let level = if has_phi { "INFO" } else { *self.random.pick(&["INFO", "INFO", "INFO", "INFO", "DEBUG", "WARN", "ERROR"]) };
        let severity_number = match level {
            "DEBUG" => severity::DEBUG,
            "INFO" => severity::INFO,
            "WARN" => severity::WARN,
            _ => severity::ERROR,
        };
        let observed = TIMESTAMPS_START_NANOS + self.random.below(1u64 << 40);
        let mut record = Message::new();
        record.fixed64(1, observed).varint(2, severity_number).string(3, level);
        let logs_structured_json = self.random.chance(0.3);
        let body = if logs_structured_json { self.structured_json_body(level, &message, service) } else { message };
        record.message(5, &string_value(&body));
        if self.random.chance(0.6) {
            record.bytes(9, &self.random.bytes(16)).bytes(10, &self.random.bytes(8));
        }
        record.string_attribute(6, "thread.name", &format!("pool-{}-thread-{}", self.random.between(1, 8), self.random.between(1, 32)));
        record.string_attribute(
            6,
            "code.namespace",
            &format!("com.clinic.{}.{}", service.replace('-', "."), self.random.pick(&["Handler", "Worker", "Repository", "Client", "Job"])),
        );
        if self.random.chance(0.5) {
            record.string_attribute(6, "request.id", &uuid(&mut self.random));
        }
        if self.random.chance(0.3) {
            record.string_attribute(6, "tenant.id", &format!("clinic-{:03}", self.random.below(120)));
        }
        if self.random.chance(0.1) {
            let tags = [
                string_value(self.random.pick(&["scheduling", "billing", "labs"])),
                string_value(self.random.pick(&["v2", "beta"])),
            ];
            record.message(6, &key_value("tags", &array_value(&tags)));
        }
        record
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_otlp() {
        let mut traffic = Traffic::new(1, DEFAULT_PHI_RATES);
        for _ in 0..20 {
            let (_, body) = traffic.request(20);
            assert!(body.len() > 100);
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_traffic() {
        let requests = |seed| {
            let mut traffic = Traffic::new(seed, DEFAULT_PHI_RATES);
            (0..4).map(|_| traffic.request(10).1).collect::<Vec<_>>()
        };
        assert_eq!(requests(7), requests(7));
    }
}
