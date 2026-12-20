//! Synthetic patients, the same for the generator and the leak checker.
//!
//! A patient is a pure function of the run id, the batch and its index, so `leakcheck` can
//! rebuild every value the generator planted and search the backend for it. None of it is real:
//! names come from fixed lists, phone numbers from the fictional 555-01xx range, emails from
//! `example.org`, addresses from documentation ranges.

use std::net::Ipv6Addr;

const FIRST: [&str; 24] = [
    "Avery",
    "Jordan",
    "Riley",
    "Morgan",
    "Casey",
    "Quinn",
    "Amara",
    "Mateo",
    "Ingrid",
    "Tomasz",
    "Yuki",
    "Priya",
    "Kwame",
    "Sofia",
    "Darius",
    "Leilani",
    "Anouk",
    "Emeka",
    "Marisol",
    "Henrik",
    "Nadia",
    "Oluwaseun",
    "Beatriz",
    "Callum",
];
const LAST: [&str; 24] = [
    "Okafor",
    "Lindqvist",
    "Tanaka",
    "Moreau",
    "Haddad",
    "Novak",
    "Castellanos",
    "Abernathy",
    "Nakamura",
    "Petrov",
    "Oyelaran",
    "Fitzgerald",
    "Varga",
    "Delacroix",
    "Mbeki",
    "Sorensen",
    "Kowalczyk",
    "Brennan",
    "Achterberg",
    "Iwu",
    "Halvorsen",
    "Quispe",
    "Whitlock",
    "Zielinski",
];
const STREETS: [&str; 8] = [
    "Elm Street",
    "Maple Avenue",
    "Harbor Road",
    "Juniper Lane",
    "Cedar Court",
    "Willow Drive",
    "Orchard Way",
    "Linden Boulevard",
];
const CITIES: [(&str, &str, u32); 6] = [
    ("Springfield", "IL", 62704),
    ("Riverton", "WY", 82501),
    ("Fairview", "OR", 97024),
    ("Madison", "WI", 53703),
    ("Greenville", "SC", 29601),
    ("Salem", "MA", 1970),
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// One synthetic patient. Every field is PHI.
#[derive(Clone, Debug)]
pub struct Patient {
    pub first: &'static str,
    pub last: &'static str,
    /// Eight digits, as a hospital's record system might issue them.
    pub mrn: String,
    pub ssn: String,
    /// Year, month and day of birth.
    pub birth: (u32, u32, u32),
    pub phone: String,
    pub email: String,
    pub street: String,
    /// City, state and ZIP code.
    pub city: String,
    pub zip: String,
    /// A documentation address, 2001:db8::/32.
    pub ip: Ipv6Addr,
    /// A health plan member id.
    pub member_id: String,
}

impl Patient {
    pub fn new(run: u32, batch: u64, index: u32) -> Self {
        let mut rng = Rng::new(u64::from(run) << 32 ^ batch << 16 ^ u64::from(index));
        let first = FIRST[rng.below(FIRST.len() as u64) as usize];
        let last = LAST[rng.below(LAST.len() as u64) as usize];
        let (city, state, zip) = CITIES[rng.below(CITIES.len() as u64) as usize];
        // SSN area numbers 001-665 and 667-899 are the valid ones.
        let mut area = 1 + rng.below(898);
        if area == 666 {
            area = 667;
        }
        let birth = (
            1935 + rng.below(70) as u32,
            1 + rng.below(12) as u32,
            1 + rng.below(28) as u32,
        );
        Patient {
            first,
            last,
            mrn: format!("{:08}", 10_000_000 + rng.below(89_999_999)),
            ssn: format!(
                "{area:03}-{:02}-{:04}",
                1 + rng.below(99),
                1 + rng.below(9999)
            ),
            birth,
            phone: format!("(202) 555-01{:02}", rng.below(100)),
            email: format!(
                "{}.{}{}@example.org",
                first.to_lowercase(),
                last.to_lowercase(),
                rng.below(100)
            ),
            street: format!(
                "{} {}",
                100 + rng.below(9900),
                STREETS[rng.below(STREETS.len() as u64) as usize]
            ),
            city: format!("{city}, {state} {zip:05}"),
            zip: format!("{zip:05}"),
            ip: Ipv6Addr::new(
                0x2001,
                0x0db8,
                0xc0de,
                (run >> 16) as u16,
                run as u16,
                batch as u16,
                0,
                index as u16 + 1,
            ),
            member_id: format!("W{:09}", rng.below(1_000_000_000)),
        }
    }

    pub fn name(&self) -> String {
        format!("{} {}", self.first, self.last)
    }

    /// 1962-03-14
    pub fn dob_iso(&self) -> String {
        let (y, m, d) = self.birth;
        format!("{y}-{m:02}-{d:02}")
    }

    /// 03/14/1962
    pub fn dob_us(&self) -> String {
        let (y, m, d) = self.birth;
        format!("{m:02}/{d:02}/{y}")
    }

    /// March 14, 1962
    pub fn dob_long(&self) -> String {
        let (y, m, d) = self.birth;
        format!("{} {d}, {y}", MONTHS[m as usize - 1])
    }

    /// Every value of this patient that must not reach the backend, by its kind. A leak of any
    /// one of them, alone or inside other text, counts.
    pub fn identifiers(&self) -> Vec<(Kind, String)> {
        vec![
            (Kind::Name, self.name()),
            (Kind::Surname, self.last.to_owned()),
            (Kind::Mrn, self.mrn.clone()),
            (Kind::Ssn, self.ssn.clone()),
            (Kind::BirthDate, self.dob_iso()),
            (Kind::BirthDate, self.dob_us()),
            (Kind::BirthDate, self.dob_long()),
            (Kind::Phone, self.phone.clone()),
            (Kind::Email, self.email.clone()),
            (Kind::Address, self.street.clone()),
            (Kind::Zip, self.zip.clone()),
            (Kind::Ip, self.ip.to_string()),
            (Kind::MemberId, self.member_id.clone()),
        ]
    }
}

/// The kinds of identifier the generator plants, for the leak checker's report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Name,
    Surname,
    Mrn,
    Ssn,
    BirthDate,
    Phone,
    Email,
    Address,
    Zip,
    Ip,
    MemberId,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Name => "full name",
            Kind::Surname => "surname",
            Kind::Mrn => "medical record number",
            Kind::Ssn => "social security number",
            Kind::BirthDate => "date of birth",
            Kind::Phone => "phone number",
            Kind::Email => "email address",
            Kind::Address => "street address",
            Kind::Zip => "ZIP code",
            Kind::Ip => "IP address",
            Kind::MemberId => "health plan member id",
        }
    }
}

/// Text the generator sends that isn't PHI and should arrive intact, to measure over-redaction.
pub const KEEP: [&str; 8] = [
    "GET /patients/{id}/labs",
    "SELECT clinic.lab_results",
    "lab results ready",
    "ClinicPortal/4.2 (iPad)",
    "ConsentError",
    "postgresql",
    "reminder sent",
    "eligibility check failed",
];

/// The patient index where `--hostile`'s patients start, one per trick.
pub const HOSTILE_BASE: u32 = 1000;

/// The generator's `--hostile` tricks, in the order of their patients.
pub const TRICKS: [&str; 5] = ["unknown", "dup-value", "dup-key", "nested", "in-value"];

/// The kind of value a hostile trick plants.
pub fn trick_plants(trick: &str) -> Kind {
    match trick {
        "unknown" | "nested" => Kind::Name,
        "dup-value" => Kind::Ssn,
        _ => Kind::Mrn,
    }
}

/// splitmix64: small, fast and deterministic. Test data, not cryptography.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_inputs_same_patient() {
        let (a, b) = (
            Patient::new(0xdeadbeef, 3, 1),
            Patient::new(0xdeadbeef, 3, 1),
        );
        assert_eq!(a.identifiers(), b.identifiers());
        assert_ne!(Patient::new(0xdeadbeef, 3, 2).mrn, a.mrn);
    }

    #[test]
    fn values_have_their_shapes() {
        let p = Patient::new(1, 0, 0);
        assert_eq!(p.mrn.len(), 8);
        assert_eq!(p.ssn.len(), 11);
        assert!(p.email.ends_with("@example.org"));
        assert!(p.phone.starts_with("(202) 555-01"));
    }
}
