use std::collections::BTreeMap;

use random::SplitMix64;
use synth::{Date, MONTHS};

use crate::corpus::{is_held_out_of_dev, Split};
use crate::dates::{date_segments, month_abbreviation, weekday_abbreviation, DateFormat, DATE_FORMATS, DATE_FORMATS_WITH_A_NAMED_MONTH};
use crate::labeled_text::{labeled, optionally_labeled, person_name, plain, LabeledText, Segment};
use crate::names::{self, Origin};
use crate::person::{fold_to_ascii, fold_to_capitalized_ascii, initial, Person, PersonKind};
use crate::secrets;
use crate::templates;

#[derive(Clone)]
struct City {
    name: &'static str,
    state: &'static str,
    zip: String,
}

pub struct Filler<'random> {
    pub random: &'random mut SplitMix64,
    split: Split,
    people: BTreeMap<&'static str, Person>,
    slot_values: BTreeMap<String, Vec<Segment>>,
    birth_date: Option<Date>,
    city: Option<City>,
}

impl<'random> Filler<'random> {
    pub fn new(random: &'random mut SplitMix64, split: Split) -> Filler<'random> {
        Filler { random, split, people: BTreeMap::new(), slot_values: BTreeMap::new(), birth_date: None, city: None }
    }

    pub fn format_index(&mut self, count: usize) -> usize {
        format_index_for(self.split, self.random, count)
    }

    fn origins(&self) -> &'static [Origin] {
        if self.split == Split::HeldOut { names::HELD_OUT_ORIGINS } else { names::ORIGINS }
    }

    fn pick_origin(&mut self) -> &'static Origin {
        let total: u64 = self.origins().iter().map(|origin| origin.weight_percent).sum();
        let mut remaining = self.random.below(total);
        for origin in self.origins() {
            if remaining < origin.weight_percent {
                return origin;
            }
            remaining -= origin.weight_percent;
        }
        &self.origins()[0]
    }

    fn new_person(&mut self, kind: PersonKind) -> Person {
        let origin = self.pick_origin();
        let first = self.random.pick(origin.first).to_string();
        let mut last = self.random.pick(origin.last).to_string();
        match kind {
            PersonKind::Apostrophe => {
                last = self.random.pick(&["O'Donnell", "O'Connor", "N'Diaye", "O'Sullivan", "D'Souza", "D'Angelo", "Dell'Aquila", "O'Neal", "D'Amico", "Ma'afu"]).to_string()
            }
            PersonKind::Hyphenated => {
                let other = self.random.pick(origin.last).to_string();
                if other != last && !last.contains('-') {
                    last = format!("{last}-{other}");
                } else {
                    last = format!("{last}-{}", self.random.pick(&["Reyes", "Okoro", "Lindgren", "Tanabe", "Marsh"]));
                }
            }
            PersonKind::Plain => {
                if origin.name == "hispanic" && self.random.percent_chance(25) {
                    let other = self.random.pick(origin.last).to_string();
                    if other != last {
                        last = format!("{last} {other}");
                    }
                } else if self.random.percent_chance(5) && !last.contains('-') {
                    let other = self.random.pick(origin.last).to_string();
                    if other != last {
                        last = format!("{last}-{other}");
                    }
                }
            }
        }
        let middle_initial = (b'A' + self.random.below(26) as u8) as char;
        let family_name_first = self.random.percent_chance(origin.family_name_first_percent);
        Person { first, last, middle_initial, origin: origin.name, family_name_first }
    }

    fn person(&mut self, role: &'static str, kind: PersonKind) -> Person {
        if let Some(person) = self.people.get(role) {
            return person.clone();
        }
        let person = self.new_person(kind);
        self.people.insert(role, person.clone());
        person
    }

    fn username(&mut self, person: &Person) -> String {
        let first = fold_to_ascii(&person.first);
        let last = fold_to_ascii(&person.last);
        let first_initial = initial(&first);
        let number = self.random.between(1, 99);
        match self.format_index(10) {
            0 => format!("{first_initial}{last}"),
            1 => format!("{first}.{last}"),
            2 => format!("{first}_{last}"),
            3 => format!("{last}{first_initial}"),
            4 => format!("{first}{}", initial(&last)),
            5 => format!("{first}.{last}{number}"),
            6 => format!("{first_initial}.{last}"),
            7 => format!("{last}.{first}"),
            8 => format!("{first}{last}{number:02}"),
            _ => format!("{first}-{last}"),
        }
    }

    fn birth_date(&mut self) -> Date {
        if let Some(date) = self.birth_date {
            return date;
        }
        let date = Date::random(self.random, 1931, 2019);
        self.birth_date = Some(date);
        date
    }

    fn recent_date(&mut self) -> Date {
        Date::random(self.random, 2023, 2026)
    }

    fn date_in_some_format(&mut self, date: Date) -> Vec<Segment> {
        let format = DATE_FORMATS[self.format_index(DATE_FORMATS.len())];
        date_segments(date, format)
    }

    fn street(&mut self, with_unit: bool) -> String {
        let random = &mut *self.random;
        let number = random.between(1, 19999);
        let direction = if random.percent_chance(25) { format!("{} ", random.pick(names::DIRECTIONS)) } else { String::new() };
        let name = random.pick(names::STREET_NAMES);
        let suffix = random.pick(names::STREET_SUFFIXES);
        let mut street = format!("{number} {direction}{name} {suffix}");
        if with_unit {
            let unit = match random.below(4) {
                0 => format!(" Apt {}{}", random.between(1, 30), random.pick(&["A", "B", "C", ""])),
                1 => format!(" Unit {}", random.between(1, 400)),
                2 => format!(" #{}", random.between(100, 999)),
                _ => format!(" Suite {}", random.between(100, 950)),
            };
            street.push_str(&unit);
        }
        street
    }

    fn new_city(&mut self) -> City {
        let (name, state, zip_prefix) = *self.random.pick(names::CITIES);
        City { name, state, zip: format!("{zip_prefix:03}{:02}", self.random.below(100)) }
    }

    fn patient_city(&mut self) -> City {
        if let Some(city) = &self.city {
            return city.clone();
        }
        let city = self.new_city();
        self.city = Some(city.clone());
        city
    }

    fn birth_month_and_day(&mut self) -> String {
        let date = self.birth_date();
        if self.random.percent_chance(50) { format!("{} {}", date.month_name(), date.day) } else { format!("{:02}/{:02}", date.month, date.day) }
    }

    fn phi_slot(&mut self, slot: &str) -> Option<Vec<Segment>> {
        let segments = match slot {
            "name" | "first" | "last" | "name_lc" | "first_lc" | "last_lc" | "name_uc" | "last_uc" | "last_first"
            | "last_first_uc" | "last_init" | "init_last" | "first_init" | "first_mi_last" | "user" | "email"
            | "email_urlenc" | "name_plus" | "name_pct" | "user_path" => {
                let patient = self.person("patient", PersonKind::Plain);
                self.person_slot(&patient, slot)
            }
            "q_name" | "q_first" | "q_last" | "q_init_last" => {
                let other = self.person("other", PersonKind::Plain);
                self.person_slot(&other, &slot["q_".len()..])
            }
            "r_name" | "r_first" => {
                let relative = self.person("relative", PersonKind::Plain);
                self.person_slot(&relative, &slot["r_".len()..])
            }
            "dr_last" | "dr_name" | "dr_init_last" | "dr_first_init" => {
                let doctor = self.person("doctor", PersonKind::Plain);
                self.person_slot(&doctor, &slot["dr_".len()..])
            }
            "name_apos" | "last_apos" => {
                let person = self.person("apostrophe", PersonKind::Apostrophe);
                self.person_slot(&person, if slot == "name_apos" { "name" } else { "last" })
            }
            "name_hyph" | "last_hyph" => {
                let person = self.person("hyphenated", PersonKind::Hyphenated);
                self.person_slot(&person, if slot == "name_hyph" { "name" } else { "last" })
            }
            "native" => {
                let names = if self.split == Split::HeldOut { names::HELD_OUT_NATIVE_SCRIPT_NAMES } else { names::NATIVE_SCRIPT_NAMES };
                let (name, script) = *self.random.pick(names);
                vec![person_name(name, &format!("script:{script}"))]
            }
            "dob" => {
                let date = self.birth_date();
                self.date_in_some_format(date)
            }
            "dob_iso" => date_segments(self.birth_date(), DateFormat::Iso),
            "dob_slash" => date_segments(self.birth_date(), DateFormat::Us),
            "dob_long" => {
                let date = self.birth_date();
                date_segments(date, *self.random.pick(&DATE_FORMATS_WITH_A_NAMED_MONTH))
            }
            "dob_md" => vec![labeled(&self.birth_month_and_day(), "DATE_TIME")],
            "visit_date" | "visit_date2" => {
                let date = self.recent_date();
                self.date_in_some_format(date)
            }
            "visit_date_iso" => date_segments(self.recent_date(), DateFormat::Iso),
            "visit_compact" => date_segments(self.recent_date(), DateFormat::Compact),
            "visit_dt" => self.visit_date_and_time_of_day(),
            "ssn" => vec![labeled(&self.social_security_number(), "US_SSN")],
            "mrn" | "mrn2" => vec![labeled(&self.medical_record_number(), "MEDICAL_RECORD_NUMBER")],
            "member" => vec![labeled(&self.member_id(), "US_HEALTH_INSURANCE_MEMBER_ID")],
            "mbi" => vec![labeled(&self.medicare_beneficiary_identifier(), "US_MBI")],
            "phone" | "phone2" => vec![labeled(&self.phone_number(), "PHONE_NUMBER")],
            "phone_e164" => {
                let text = format!("+1{}5550{}", self.random.pick(names::AREA_CODES), self.random.between(100, 199));
                vec![labeled(&text, "PHONE_NUMBER")]
            }
            "cc" => vec![labeled(&self.credit_card_number(), "CREDIT_CARD")],
            "ip" => vec![labeled(&self.ip_address(), "IP_ADDRESS")],
            "dl" => vec![labeled(&self.driver_license(), "US_DRIVER_LICENSE")],
            "passport" => vec![labeled(&self.passport_number(), "US_PASSPORT")],
            "bank" => vec![labeled(&self.bank_account_number(), "US_BANK_NUMBER")],
            "itin" => vec![labeled(&self.individual_taxpayer_number(), "US_ITIN")],
            "iban" => vec![labeled(&self.iban(), "IBAN_CODE")],
            "claim" => vec![labeled(&self.claim_number(), "US_CLAIM_NUMBER")],
            "rx" => vec![labeled(&self.prescription_number(), "US_PRESCRIPTION_NUMBER")],
            "pa" => vec![labeled(&self.prior_authorization_number(), "US_PRIOR_AUTHORIZATION_NUMBER")],
            "ref" => vec![labeled(&self.referral_number(), "US_REFERRAL_NUMBER")],
            "street" | "street2" => {
                let with_unit = self.random.percent_chance(10);
                vec![labeled(&self.street(with_unit), "LOCATION")]
            }
            "street_unit" => vec![labeled(&self.street(true), "LOCATION")],
            "street_uc" => vec![labeled(&self.street(false).to_uppercase(), "LOCATION")],
            "street_plus" => vec![labeled(&self.street(false).replace(' ', "+"), "LOCATION")],
            "pobox" => {
                let text = format!("{} {}", self.random.pick(&["PO Box", "P.O. Box", "POB"]), self.random.between(10, 9999));
                vec![labeled(&text, "LOCATION")]
            }
            "city" => vec![labeled(self.patient_city().name, "LOCATION")],
            "city_uc" => vec![labeled(&self.patient_city().name.to_uppercase(), "LOCATION")],
            "city2" => vec![labeled(self.new_city().name, "LOCATION")],
            "state_opt" => vec![optionally_labeled(self.patient_city().state, "LOCATION")],
            "zip" => vec![labeled(&self.patient_city().zip, "US_ZIP_CODE")],
            "zip4" => {
                let zip = self.patient_city().zip;
                vec![labeled(&format!("{zip}-{}", self.random.digits(4)), "US_ZIP_CODE")]
            }
            "csz" => self.city_state_and_zip(),
            other => return secrets::segments(other, self.random, |random, count| format_index_for(self.split, random, count)),
        };
        Some(segments)
    }

    fn visit_date_and_time_of_day(&mut self) -> Vec<Segment> {
        let date = self.recent_date();
        let (hour, minute) = (self.random.between(7, 18), *self.random.pick(&[0u64, 15, 30, 45]));
        let (date_text, gap, time_of_day) = match self.format_index(4) {
            0 => (date.iso(), "T", format!("{hour:02}:{minute:02}:00")),
            1 => (date.iso(), " ", format!("{hour:02}:{minute:02}")),
            2 => (
                date.long(),
                " at ",
                format!("{}:{minute:02} {}", if hour > 12 { hour - 12 } else { hour }, if hour >= 12 { "PM" } else { "AM" }),
            ),
            _ => (date.us(), " ", format!("{hour:02}{minute:02}")),
        };
        vec![labeled(&date_text, "DATE_TIME"), plain(gap), optionally_labeled(&time_of_day, "DATE_TIME")]
    }

    fn city_state_and_zip(&mut self) -> Vec<Segment> {
        let City { name, state, zip } = self.patient_city();
        match self.format_index(4) {
            0 => vec![labeled(name, "LOCATION"), plain(", "), optionally_labeled(state, "LOCATION"), plain(" "), labeled(&zip, "US_ZIP_CODE")],
            1 => vec![labeled(name, "LOCATION"), plain(" "), optionally_labeled(state, "LOCATION"), plain(" "), labeled(&zip, "US_ZIP_CODE")],
            2 => vec![
                labeled(name, "LOCATION"),
                plain(", "),
                optionally_labeled(state_name(state), "LOCATION"),
                plain(" "),
                labeled(&zip, "US_ZIP_CODE"),
            ],
            _ => {
                let zip_plus_four = format!("{zip}-{}", self.random.digits(4));
                vec![
                    labeled(&name.to_uppercase(), "LOCATION"),
                    plain(" "),
                    optionally_labeled(state, "LOCATION"),
                    plain(" "),
                    labeled(&zip_plus_four, "US_ZIP_CODE"),
                ]
            }
        }
    }

    fn person_slot(&mut self, person: &Person, form: &str) -> Vec<Segment> {
        let origin = person.origin;
        let text = match form {
            "name" => person.full_name(),
            "first" => person.first.clone(),
            "last" => person.last.clone(),
            "name_lc" => person.full_name().to_lowercase(),
            "first_lc" => person.first.to_lowercase(),
            "last_lc" => person.last.to_lowercase(),
            "name_uc" => person.full_name().to_uppercase(),
            "last_uc" => person.last.to_uppercase(),
            "last_first" => format!("{}, {}", person.last, person.first),
            "last_first_uc" => format!("{}, {}", person.last, person.first).to_uppercase(),
            "last_init" => format!("{}, {}.", person.last, initial(&person.first)),
            "init_last" => format!("{}. {}", initial(&person.first), person.last),
            "first_init" => format!("{} {}.", person.first, initial(&person.last)),
            "first_mi_last" => format!("{} {}. {}", person.first, person.middle_initial, person.last),
            "user" | "user_path" => self.username(person),
            "email" | "email_urlenc" => {
                let local_part = if self.random.percent_chance(10) { format!("{}+portal", self.username(person)) } else { self.username(person) };
                let domain = self.random.pick(names::EMAIL_DOMAINS);
                let at_sign = if form == "email" { "@" } else { "%40" };
                return vec![labeled(&format!("{local_part}{at_sign}{domain}"), "EMAIL_ADDRESS")];
            }
            "name_plus" => person.full_name().replace(' ', "+"),
            "name_pct" => fold_to_capitalized_ascii(&person.first) + "%20" + &fold_to_capitalized_ascii(&person.last),
            _ => person.full_name(),
        };
        vec![person_name(&text, origin)]
    }

    fn filler_slot(&mut self, slot: &str) -> String {
        let random = &mut *self.random;
        match slot {
            "ts" | "ts2" => {
                let date = Date::random(random, 2025, 2026);
                let time = random.time_of_day();
                match random.below(3) {
                    0 => format!("{}T{time}.{:03}Z", date.iso(), random.below(1000)),
                    1 => format!("{}T{time}Z", date.iso()),
                    _ => format!("{}T{time}.{}+00:00", date.iso(), random.digits(6)),
                }
            }
            "ts_space" => {
                let date = Date::random(random, 2025, 2026);
                format!("{} {}", date.iso(), random.time_of_day())
            }
            "syslog_ts" => {
                let date = Date { year: 2026, month: random.between(1, 12) as u32, day: random.between(1, 28) as u32 };
                format!("{} {:>2} {}", month_abbreviation(date), date.day, random.time_of_day())
            }
            "nginx_ts" => {
                let date = Date::random(random, 2025, 2026);
                format!("{:02}/{}/{}:{} +0000", date.day, month_abbreviation(date), date.year, random.time_of_day())
            }
            "rfc1123" => {
                let date = Date::random(random, 2025, 2026);
                format!("{}, {:02} {} {} {} GMT", weekday_abbreviation(date), date.day, month_abbreviation(date), date.year, random.time_of_day())
            }
            "date_plain" => Date::random(random, 2025, 2027).iso(),
            "date_long_plain" => Date::random(random, 2025, 2027).long(),
            "month_year" => format!("{} {}", MONTHS[random.below(12) as usize], random.between(2024, 2026)),
            "epoch" => format!("17{}", random.digits(8)),
            "epoch_ms" => format!("17{}", random.digits(11)),
            "time" => format!("{:02}:{:02}", random.between(7, 19), random.below(60)),
            "hh" => format!("{:02}", random.below(24)),
            "ss" => format!("{:02}", random.below(60)),
            "mmdd" => format!("{:02}{:02}", random.between(1, 12), random.between(1, 28)),
            "uuid" => random.uuid(),
            "hex" => random.hex_digits(32),
            "span" => random.hex_digits(16),
            "hex8" => random.hex_digits(8),
            "sha" => random.hex_digits(7),
            "sha256" => random.hex_digits(64),
            "n" => random.between(1, 999).to_string(),
            "n4" => random.between(1000, 9999).to_string(),
            "d" => random.below(10).to_string(),
            "big" => random.between(10_000, 99_999_999).to_string(),
            "ms" => random.between(1, 4999).to_string(),
            "ms3" => format!("{:03}", random.below(1000)),
            "port" => random.pick(&["8080", "8443", "9090", "3000", "5432", "6379", "9092", "4317", "4318", "50051"]).to_string(),
            "pid" => random.between(100, 65000).to_string(),
            "pct" => format!("{}.{}", random.below(100), random.digits(2)),
            "amount" => format!("{}.{}", random.between(5, 2400), random.digits(2)),
            "age" => random.between(19, 88).to_string(),
            "level" => random.pick(&["INFO", "WARN", "ERROR", "DEBUG", "INFO", "INFO"]).to_string(),
            "level_lc" => random.pick(&["info", "warn", "error", "debug", "info"]).to_string(),
            "method" => random.pick(&["GET", "POST", "PUT", "PATCH", "DELETE"]).to_string(),
            "status" => random.pick(&["200", "201", "204", "400", "401", "403", "404", "409", "422", "500", "502", "503"]).to_string(),
            "weekday" => random.pick(&["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]).to_string(),
            "sexw" => random.pick(&["F", "M", "female", "male", "woman", "man"]).to_string(),
            "ver" => match random.below(4) {
                0 => format!("{}.{}.{}", random.below(5), random.below(30), random.below(20)),
                1 => format!("v{}.{}.{}", random.below(5), random.below(30), random.below(20)),
                2 => format!("{}.{}.{}-rc.{}", random.below(5), random.below(30), random.below(20), random.between(1, 5)),
                _ => format!("2025.{}.{}", random.between(1, 12), random.below(30)),
            },
            "pod" => {
                let service = random.pick(templates::SERVICES).to_string();
                format!("{service}-{}-{}", random.hex_digits(10), random.hex_digits(5))
            }
            "region" => random.pick(&["us-east-1", "us-west-2", "eu-west-1", "eu-central-1", "ap-southeast-2", "ca-central-1"]).to_string(),
            "tenant" => match random.below(3) {
                0 => format!("tenant-{:04}", random.below(10000)),
                1 => format!("t_{}", random.hex_digits(6)),
                _ => format!("org-{}", random.between(10, 999)),
            },
            other => templates::filler_words(other)
                .map(|words| random.pick(words).to_string())
                .unwrap_or_else(|| panic!("unknown slot {other}")),
        }
    }

    pub fn fill(&mut self, template: &str, text: &mut LabeledText) {
        let mut rest = template;
        while let Some(open) = rest.find(templates::SLOT_OPEN) {
            text.push(&plain(&rest[..open]));
            let after_open = &rest[open + templates::SLOT_OPEN.len_utf8()..];
            let close = after_open.find(templates::SLOT_CLOSE).unwrap_or_else(|| panic!("unclosed slot in {template}"));
            let slot = &after_open[..close];
            rest = &after_open[close + templates::SLOT_CLOSE.len_utf8()..];
            if let Some(segments) = self.slot_values.get(slot) {
                for segment in segments {
                    text.push(segment);
                }
                continue;
            }
            if let Some(segments) = self.phi_slot(slot) {
                for segment in &segments {
                    text.push(segment);
                }
                self.slot_values.insert(slot.to_string(), segments);
            } else {
                let filler = self.filler_slot(slot);
                if filler.contains(templates::SLOT_OPEN) {
                    self.fill(&filler, text);
                } else {
                    text.push(&plain(&filler));
                }
            }
        }
        text.push(&plain(rest));
    }
}

fn format_index_for(split: Split, random: &mut SplitMix64, count: usize) -> usize {
    match split {
        Split::Test | Split::HeldOut => random.below(count as u64) as usize,
        Split::Dev => {
            let allowed: Vec<usize> = (0..count).filter(|index| count < 4 || !is_held_out_of_dev(*index)).collect();
            *random.pick(&allowed)
        }
    }
}

fn state_name(abbreviation: &'static str) -> &'static str {
    names::STATE_NAMES
        .iter()
        .find(|(state, _)| *state == abbreviation)
        .map_or(abbreviation, |(_, name)| *name)
}
