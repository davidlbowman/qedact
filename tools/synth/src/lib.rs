use std::net::Ipv6Addr;

use random::SplitMix64;

pub const FIRST_NAMES: [&str; 24] = [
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
pub const LAST_NAMES: [&str; 24] = [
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
pub const MONTHS: [&str; 12] = [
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

const SSN_EXCLUDED_AREA: u64 = 666;

#[derive(Clone, Debug)]
pub struct Patient {
    pub first_name: &'static str,
    pub last_name: &'static str,
    pub medical_record_number: String,
    pub social_security_number: String,
    pub birth_date: Date,
    pub phone: String,
    pub email: String,
    pub street: String,
    pub city_state_zip: String,
    pub zip: String,
    pub documentation_ip: Ipv6Addr,
    pub member_id: String,
}

#[derive(Clone, Copy, Debug)]
pub struct Date {
    pub year: u32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    pub fn random(random: &mut SplitMix64, first_year: u64, last_year: u64) -> Date {
        Date { year: random.between(first_year, last_year) as u32, month: random.between(1, 12) as u32, day: random.between(1, 28) as u32 }
    }

    pub fn month_name(self) -> &'static str {
        MONTHS[self.month as usize - 1]
    }

    pub fn iso(self) -> String {
        let Date { year, month, day } = self;
        format!("{year}-{month:02}-{day:02}")
    }

    pub fn us(self) -> String {
        let Date { year, month, day } = self;
        format!("{month:02}/{day:02}/{year}")
    }

    pub fn long(self) -> String {
        format!("{} {}, {}", self.month_name(), self.day, self.year)
    }
}

impl Patient {
    pub fn new(run: u32, batch: u64, index: u32) -> Self {
        let mut random = SplitMix64::new((u64::from(run) << 32 ^ batch << 16 ^ u64::from(index)) ^ 0x9e37_79b9_7f4a_7c15);
        let first_name = *random.pick(&FIRST_NAMES);
        let last_name = *random.pick(&LAST_NAMES);
        let (city, state, zip) = *random.pick(&CITIES);
        let mut area = 1 + random.below(898);
        if area == SSN_EXCLUDED_AREA {
            area += 1;
        }
        let birth_date = Date::random(&mut random, 1935, 2004);
        Patient {
            first_name,
            last_name,
            medical_record_number: format!("{:08}", 10_000_000 + random.below(89_999_999)),
            social_security_number: format!("{area:03}-{:02}-{:04}", 1 + random.below(99), 1 + random.below(9999)),
            birth_date,
            phone: format!("(202) 555-01{:02}", random.below(100)),
            email: format!("{}.{}{}@example.org", first_name.to_lowercase(), last_name.to_lowercase(), random.below(100)),
            street: format!("{} {}", 100 + random.below(9900), random.pick(&STREETS)),
            city_state_zip: format!("{city}, {state} {zip:05}"),
            zip: format!("{zip:05}"),
            documentation_ip: Ipv6Addr::new(0x2001, 0x0db8, 0xc0de, (run >> 16) as u16, run as u16, batch as u16, 0, index as u16 + 1),
            member_id: format!("W{:09}", random.below(1_000_000_000)),
        }
    }

    pub fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name)
    }

    pub fn address(&self) -> String {
        format!("{}, {}", self.street, self.city_state_zip)
    }

    pub fn planted_values(&self) -> Vec<(Kind, String)> {
        vec![
            (Kind::FullName, self.full_name()),
            (Kind::Surname, self.last_name.to_owned()),
            (Kind::MedicalRecordNumber, self.medical_record_number.clone()),
            (Kind::SocialSecurityNumber, self.social_security_number.clone()),
            (Kind::BirthDate, self.birth_date.iso()),
            (Kind::BirthDate, self.birth_date.us()),
            (Kind::BirthDate, self.birth_date.long()),
            (Kind::Phone, self.phone.clone()),
            (Kind::Email, self.email.clone()),
            (Kind::StreetAddress, self.street.clone()),
            (Kind::Zip, self.zip.clone()),
            (Kind::IpAddress, self.documentation_ip.to_string()),
            (Kind::MemberId, self.member_id.clone()),
        ]
    }
}

pub fn patients(run: u32, batch: u64, count: u32) -> impl Iterator<Item = Patient> {
    (0..count).map(move |index| Patient::new(run, batch, index))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    FullName,
    Surname,
    MedicalRecordNumber,
    SocialSecurityNumber,
    BirthDate,
    Phone,
    Email,
    StreetAddress,
    Zip,
    IpAddress,
    MemberId,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::FullName => "full name",
            Kind::Surname => "surname",
            Kind::MedicalRecordNumber => "medical record number",
            Kind::SocialSecurityNumber => "social security number",
            Kind::BirthDate => "date of birth",
            Kind::Phone => "phone number",
            Kind::Email => "email address",
            Kind::StreetAddress => "street address",
            Kind::Zip => "ZIP code",
            Kind::IpAddress => "IP address",
            Kind::MemberId => "health plan member id",
        }
    }

    fn is_name(self) -> bool {
        matches!(self, Kind::FullName | Kind::Surname)
    }
}

pub const TEXT_THAT_MUST_ARRIVE_INTACT: [&str; 8] = [
    "GET /patients/{id}/labs",
    "SELECT clinic.lab_results",
    "lab results ready",
    "ClinicPortal/4.2 (iPad)",
    "ConsentError",
    "postgresql",
    "reminder sent",
    "eligibility check failed",
];

const FIRST_HOSTILE_PATIENT_INDEX: u32 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostileTrick {
    UnknownField,
    DuplicateValue,
    DuplicateKey,
    DeeplyNested,
    InAllowedValue,
}

impl HostileTrick {
    pub const ALL: [HostileTrick; 5] =
        [HostileTrick::UnknownField, HostileTrick::DuplicateValue, HostileTrick::DuplicateKey, HostileTrick::DeeplyNested, HostileTrick::InAllowedValue];

    pub fn name(self) -> &'static str {
        match self {
            HostileTrick::UnknownField => "unknown",
            HostileTrick::DuplicateValue => "dup-value",
            HostileTrick::DuplicateKey => "dup-key",
            HostileTrick::DeeplyNested => "nested",
            HostileTrick::InAllowedValue => "in-value",
        }
    }

    fn planted_kind(self) -> Kind {
        match self {
            HostileTrick::UnknownField | HostileTrick::DeeplyNested => Kind::FullName,
            HostileTrick::DuplicateValue => Kind::SocialSecurityNumber,
            HostileTrick::DuplicateKey | HostileTrick::InAllowedValue => Kind::MedicalRecordNumber,
        }
    }

    pub fn plants(self, kind: Kind) -> bool {
        match self.planted_kind() {
            Kind::FullName => kind.is_name(),
            planted => planted == kind,
        }
    }

    pub fn patient(self, run: u32, batch: u64) -> Patient {
        Patient::new(run, batch, FIRST_HOSTILE_PATIENT_INDEX + self.position() as u32)
    }

    pub fn position(self) -> usize {
        HostileTrick::ALL.iter().position(|trick| *trick == self).unwrap_or(0)
    }
}

pub fn parse_run_id(text: &str) -> Result<u32, String> {
    let number = if text.len() == 8 { u32::from_str_radix(text, 16).ok() } else { None };
    number.ok_or_else(|| "the run id must be eight hex digits".to_string())
}

pub fn random_run_id() -> String {
    let mut bytes = [0u8; 4];
    crypto::random::fill(&mut bytes);
    format!("{:08x}", u32::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_run_batch_and_index_give_the_same_patient() {
        let (first, second) = (Patient::new(0xdeadbeef, 3, 1), Patient::new(0xdeadbeef, 3, 1));
        assert_eq!(first.planted_values(), second.planted_values());
        assert_ne!(Patient::new(0xdeadbeef, 3, 2).medical_record_number, first.medical_record_number);
    }

    #[test]
    fn values_have_their_shapes() {
        let patient = Patient::new(1, 0, 0);
        assert_eq!(patient.medical_record_number.len(), 8);
        assert_eq!(patient.social_security_number.len(), 11);
        assert!(patient.email.ends_with("@example.org"));
        assert!(patient.phone.starts_with("(202) 555-01"));
    }

    #[test]
    fn run_ids_are_eight_hex_digits() {
        assert_eq!(parse_run_id("00c0ffee"), Ok(0xc0ffee));
        assert!(parse_run_id("c0ffee").is_err());
        assert!(parse_run_id("nothex!!").is_err());
        assert!(parse_run_id(&random_run_id()).is_ok());
    }
}
