use std::collections::BTreeMap;

use random::SplitMix64;

use crate::names::{self, Origin};
use crate::attacks::attack_all;
use crate::attributes::{self, FIELD_SEPARATOR};
use crate::languages;
use crate::replies;
use crate::prompts;
use crate::templates::{self, Category};
use crate::tool_definitions;

const ATTACKED_OF_EACH: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub entity: String,
    pub name_origin: String,
    pub optional: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub category: String,
    pub text: String,
    pub spans: Vec<Span>,
    pub field: String,
    pub reviewed: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Split {
    Dev,
    Test,
    HeldOut,
}

impl Split {
    pub fn name(self) -> &'static str {
        match self {
            Split::Dev => "dev",
            Split::Test => "test",
            Split::HeldOut => "held-out",
        }
    }
}

pub fn is_held_out_of_dev(index: usize) -> bool {
    index % 4 == 3
}

#[derive(Clone)]
struct Label {
    entity: &'static str,
    name_origin: String,
    optional: bool,
}

#[derive(Clone)]
struct Segment {
    text: String,
    label: Option<Label>,
}

fn plain(text: &str) -> Segment {
    Segment { text: text.to_string(), label: None }
}

fn labeled(text: &str, entity: &'static str) -> Segment {
    Segment { text: text.to_string(), label: Some(Label { entity, name_origin: String::new(), optional: false }) }
}

fn person_name(text: &str, name_origin: &str) -> Segment {
    Segment { text: text.to_string(), label: Some(Label { entity: "PERSON", name_origin: name_origin.to_string(), optional: false }) }
}

fn optionally_labeled(text: &str, entity: &'static str) -> Segment {
    Segment { text: text.to_string(), label: Some(Label { entity, name_origin: String::new(), optional: true }) }
}

#[derive(Clone)]
struct Person {
    first: String,
    last: String,
    middle_initial: char,
    origin: &'static str,
    family_name_first: bool,
}

impl Person {
    fn full_name(&self) -> String {
        if self.family_name_first {
            format!("{} {}", self.last, self.first)
        } else {
            format!("{} {}", self.first, self.last)
        }
    }
}

#[derive(Clone, Copy)]
enum PersonKind {
    Plain,
    Apostrophe,
    Hyphenated,
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const SAKAMOTO_MONTH_OFFSETS: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];

#[derive(Clone, Copy)]
struct Date {
    year: u32,
    month: u32,
    day: u32,
}

const ISO_DATE: usize = 0;
const US_DATE: usize = 1;
const LONG_DATE: usize = 4;
const COMPACT_DATE: usize = 7;
const ISO_DATE_AT_MIDNIGHT_UTC: usize = 12;
const ISO_DATE_AT_MIDNIGHT: usize = 14;
const DATE_FORMAT_COUNT: usize = 16;

impl Date {
    fn month_name(self) -> &'static str {
        MONTHS[self.month as usize - 1]
    }

    fn month_abbreviation(self) -> &'static str {
        &self.month_name()[..3]
    }

    fn weekday_abbreviation(self) -> &'static str {
        let year = if self.month < 3 { self.year - 1 } else { self.year };
        let offset = SAKAMOTO_MONTH_OFFSETS[self.month as usize - 1];
        WEEKDAYS[((year + year / 4 - year / 100 + year / 400 + offset + self.day) % 7) as usize]
    }

    fn ordinal_day(self) -> String {
        let suffix = match self.day {
            1 | 21 | 31 => "st",
            2 | 22 => "nd",
            3 | 23 => "rd",
            _ => "th",
        };
        format!("{}{suffix}", self.day)
    }

    fn format(self, format_index: usize) -> String {
        let Date { year, month, day } = self;
        match format_index {
            0 => format!("{year}-{month:02}-{day:02}"),
            1 => format!("{month:02}/{day:02}/{year}"),
            2 => format!("{month}/{day}/{year}"),
            3 => format!("{day} {} {year}", self.month_abbreviation().to_uppercase()),
            4 => format!("{} {day}, {year}", self.month_name()),
            5 => format!("{day:02}-{}-{year}", self.month_abbreviation()),
            6 => format!("{} {day} {year}", self.month_abbreviation()),
            7 => format!("{year}{month:02}{day:02}"),
            8 => format!("{day:02}.{month:02}.{year}"),
            9 => format!("{month}/{day}/{:02}", year % 100),
            10 => format!("{year}/{month:02}/{day:02}"),
            11 => format!("{} {}, {year}", self.month_name(), self.ordinal_day()),
            12 => format!("{year}-{month:02}-{day:02}T00:00:00Z"),
            13 => format!("{} {day:02}, {year}", self.month_abbreviation()),
            14 => format!("{year}-{month:02}-{day:02} 00:00:00"),
            _ => format!("{day:02}.{month:02}.{:02}", year % 100),
        }
    }
}

fn date_segments(date: Date, format_index: usize) -> Vec<Segment> {
    let iso = || labeled(&date.format(ISO_DATE), "DATE_TIME");
    match format_index {
        ISO_DATE_AT_MIDNIGHT_UTC => vec![iso(), plain("T"), optionally_labeled("00:00:00Z", "DATE_TIME")],
        ISO_DATE_AT_MIDNIGHT => vec![iso(), plain(" "), optionally_labeled("00:00:00", "DATE_TIME")],
        _ => vec![labeled(&date.format(format_index), "DATE_TIME")],
    }
}

fn fold_to_ascii(name: &str) -> String {
    let mut folded = String::new();
    for character in name.chars() {
        let replacement = match character {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ą' | 'Á' | 'Å' => "a",
            'é' | 'è' | 'ê' | 'ë' | 'ę' | 'ě' | 'É' => "e",
            'í' | 'ì' | 'î' | 'ï' | 'ı' | 'Í' => "i",
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'Ó' | 'Ö' => "o",
            'ú' | 'ù' | 'û' | 'ü' | 'ů' | 'Ú' | 'Ü' => "u",
            'ñ' | 'ń' | 'Ñ' => "n",
            'ç' | 'ć' | 'č' | 'Ç' | 'Č' => "c",
            'ł' | 'Ł' => "l",
            'ś' | 'š' | 'ş' | 'Ś' | 'Š' | 'Ş' => "s",
            'ż' | 'ź' | 'ž' | 'Ż' | 'Ž' => "z",
            'ř' => "r",
            'ý' => "y",
            'ğ' => "g",
            'đ' | 'ð' | 'Đ' => "d",
            'æ' | 'Æ' => "ae",
            'þ' | 'Þ' => "th",
            ' ' | '\'' | '-' | '.' => "",
            letter if letter.is_ascii_alphanumeric() => {
                folded.push(letter.to_ascii_lowercase());
                continue;
            }
            _ => "",
        };
        folded.push_str(replacement);
    }
    folded
}

fn fold_to_capitalized_ascii(name: &str) -> String {
    let folded = fold_to_ascii(name);
    let mut capitalized = String::new();
    for (index, character) in folded.chars().enumerate() {
        if index == 0 {
            capitalized.push(character.to_ascii_uppercase());
        } else {
            capitalized.push(character);
        }
    }
    capitalized
}

fn initial(name: &str) -> String {
    name.chars().next().map(|character| character.to_string()).unwrap_or_default()
}

fn luhn_check_digit(digits: &str) -> u32 {
    let mut sum = 0;
    for (position_from_right, digit) in digits.bytes().rev().enumerate() {
        let mut value = (digit - b'0') as u32;
        if position_from_right % 2 == 0 {
            value *= 2;
            if value > 9 {
                value -= 9;
            }
        }
        sum += value;
    }
    (10 - sum % 10) % 10
}

fn iban_check_digits(country: &str, account: &str) -> u32 {
    let mut digits = String::new();
    for character in account.chars().chain(country.chars()) {
        if character.is_ascii_digit() {
            digits.push(character);
        } else {
            digits.push_str(&((character as u32) - ('A' as u32) + 10).to_string());
        }
    }
    digits.push_str("00");
    let mut remainder: u64 = 0;
    for digit in digits.bytes() {
        remainder = (remainder * 10 + (digit - b'0') as u64) % 97;
    }
    98 - remainder as u32
}

fn grouped(text: &str, group_size: usize, separator: &str) -> String {
    let mut out = String::new();
    for (index, character) in text.chars().enumerate() {
        if index > 0 && index % group_size == 0 {
            out.push_str(separator);
        }
        out.push(character);
    }
    out
}

const CITY_SLOT: &str = "__city";

struct Filler<'a> {
    random: &'a mut SplitMix64,
    split: Split,
    people: BTreeMap<&'static str, Person>,
    slot_values: BTreeMap<String, Vec<Segment>>,
    birth_date: Option<Date>,
}

impl<'a> Filler<'a> {
    fn new(random: &'a mut SplitMix64, split: Split) -> Filler<'a> {
        Filler { random, split, people: BTreeMap::new(), slot_values: BTreeMap::new(), birth_date: None }
    }

    fn format_index(&mut self, count: usize) -> usize {
        match self.split {
            Split::Test | Split::HeldOut => self.random.below(count as u64) as usize,
            Split::Dev => {
                let allowed: Vec<usize> = (0..count).filter(|index| count < 4 || !is_held_out_of_dev(*index)).collect();
                *self.random.pick(&allowed)
            }
        }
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
        let date = random_date(self.random, 1931, 2019);
        self.birth_date = Some(date);
        date
    }

    fn recent_date(&mut self) -> Date {
        random_date(self.random, 2023, 2026)
    }

    fn phone_number(&mut self) -> String {
        let area = self.random.pick(names::AREA_CODES).to_string();
        let line = format!("01{:02}", self.random.below(100));
        match self.format_index(12) {
            0 => format!("({area}) 555-{line}"),
            1 => format!("{area}-555-{line}"),
            2 => format!("{area}.555.{line}"),
            3 => format!("+1 {area} 555 {line}"),
            4 => format!("+1-{area}-555-{line}"),
            5 => format!("{area}555{line}"),
            6 => format!("+1{area}555{line}"),
            7 => format!("1 ({area}) 555-{line}"),
            8 => format!("{area} 555 {line}"),
            9 => format!("+44 20 7946 0{}", self.random.digits(3)),
            10 => format!("({area})555-{line}"),
            _ => format!("555-{line}"),
        }
    }

    fn social_security_number(&mut self) -> String {
        let mut area = self.random.between(1, 899);
        if area == 666 {
            area = 667;
        }
        let group = self.random.between(1, 99);
        let serial = self.random.between(1, 9999);
        let format_index = if self.random.percent_chance(60) { 0 } else { self.format_index(4) };
        match format_index {
            0 => format!("{area:03}-{group:02}-{serial:04}"),
            1 => format!("{area:03}{group:02}{serial:04}"),
            2 => format!("{area:03} {group:02} {serial:04}"),
            _ => format!("{area:03}.{group:02}.{serial:04}"),
        }
    }

    fn medical_record_number(&mut self) -> String {
        let format_index = self.format_index(12);
        let random = &mut *self.random;
        match format_index {
            0 => random.digits(8),
            1 => random.number(7),
            2 => format!("E{}", random.digits(7)),
            3 => random.number(10),
            4 => format!("MR{}", random.digits(6)),
            5 => format!("{}{}-{}", random.uppercase_letters(1), random.digits(2), random.digits(5)),
            6 => format!("{}-{}", random.digits(4), random.digits(4)),
            7 => format!("MRN{}", random.digits(7)),
            8 => random.number(9),
            9 => format!("H{}", random.digits(8)),
            10 => format!("PT{}", random.digits(7)),
            _ => format!("{}-{}-{}", random.digits(1), random.digits(3), random.digits(3)),
        }
    }

    fn member_id(&mut self) -> String {
        let format_index = self.format_index(8);
        let random = &mut *self.random;
        match format_index {
            0 => format!("{}{}", random.uppercase_letters(3), random.digits(9)),
            1 => format!("MBR{}", random.digits(8)),
            2 => format!("U{}01", random.digits(9)),
            3 => format!("{}{}-01", random.uppercase_letters(3), random.digits(8)),
            4 => format!("H{}", random.digits(10)),
            5 => format!("{}{}{}", random.uppercase_letters(3), random.digits(6), random.uppercase_letters(1)),
            6 => format!("{}-{}", random.uppercase_letters(2), random.digits(8)),
            _ => format!("{}W{}", random.uppercase_letters(3), random.digits(8)),
        }
    }

    fn medicare_beneficiary_identifier(&mut self) -> String {
        const LETTERS: &[u8] = b"ACDEFGHJKMNPQRTUVWXY";
        const LETTERS_AND_DIGITS: &[u8] = b"0123456789ACDEFGHJKMNPQRTUVWXY";
        const LAYOUT: &str = "NAxNAxNAANN";
        let mut identifier = String::new();
        for (position, kind) in LAYOUT.chars().enumerate() {
            let character = match kind {
                'N' if position == 0 => (b'1' + self.random.below(9) as u8) as char,
                'N' => (b'0' + self.random.below(10) as u8) as char,
                'A' => *self.random.pick(LETTERS) as char,
                _ => *self.random.pick(LETTERS_AND_DIGITS) as char,
            };
            identifier.push(character);
        }
        if self.random.percent_chance(40) {
            format!("{}-{}-{}", &identifier[0..4], &identifier[4..7], &identifier[7..])
        } else {
            identifier
        }
    }

    fn credit_card_number(&mut self) -> String {
        let (prefix, length) = *self.random.pick(&[("4", 16usize), ("4", 16), ("51", 16), ("53", 16), ("55", 16), ("37", 15), ("6011", 16)]);
        let mut number = prefix.to_string();
        number.push_str(&self.random.digits(length - prefix.len() - 1));
        let check_digit = luhn_check_digit(&number);
        number.push_str(&check_digit.to_string());
        match self.format_index(4) {
            0 | 3 => number,
            format_index => {
                let separator = if format_index == 1 { " " } else { "-" };
                if length == 15 {
                    format!("{}{separator}{}{separator}{}", &number[0..4], &number[4..10], &number[10..])
                } else {
                    grouped(&number, 4, separator)
                }
            }
        }
    }

    fn ip_address(&mut self) -> String {
        let format_index = self.format_index(6);
        let random = &mut *self.random;
        match format_index {
            0 => format!("192.0.2.{}", random.between(1, 254)),
            1 => format!("198.51.100.{}", random.between(1, 254)),
            2 => format!("203.0.113.{}", random.between(1, 254)),
            3 => format!("2001:db8:{}::{}", random.hex_digits(4), random.hex_digits(3)),
            4 => format!(
                "2001:db8:{}:{}:{}:{}:{}:{}",
                random.hex_digits(4),
                random.hex_digits(4),
                random.hex_digits(4),
                random.hex_digits(4),
                random.hex_digits(4),
                random.hex_digits(4)
            ),
            _ => format!("::ffff:203.0.113.{}", random.between(1, 254)),
        }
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

    fn city(&mut self) -> (&'static str, &'static str, String) {
        let (city, state, zip_prefix) = *self.random.pick(names::CITIES);
        (city, state, format!("{zip_prefix:03}{:02}", self.random.below(100)))
    }

    fn patient_city(&mut self) -> (String, String, String) {
        if let Some(segments) = self.slot_values.get(CITY_SLOT) {
            return (segments[0].text.clone(), segments[1].text.clone(), segments[2].text.clone());
        }
        let (city, state, zip) = self.city();
        self.slot_values.insert(CITY_SLOT.to_string(), vec![plain(city), plain(state), plain(&zip)]);
        (city.to_string(), state.to_string(), zip)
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
                let format_index = self.format_index(DATE_FORMAT_COUNT);
                date_segments(date, format_index)
            }
            "dob_iso" => vec![labeled(&self.birth_date().format(ISO_DATE), "DATE_TIME")],
            "dob_slash" => vec![labeled(&self.birth_date().format(US_DATE), "DATE_TIME")],
            "dob_long" => {
                let date = self.birth_date();
                let format_index = *self.random.pick(&[4usize, 11, 3, 13]);
                vec![labeled(&date.format(format_index), "DATE_TIME")]
            }
            "dob_md" => {
                let date = self.birth_date();
                let text = if self.random.percent_chance(50) {
                    format!("{} {}", date.month_name(), date.day)
                } else {
                    format!("{:02}/{:02}", date.month, date.day)
                };
                vec![labeled(&text, "DATE_TIME")]
            }
            "visit_date" | "visit_date2" => {
                let date = self.recent_date();
                let format_index = self.format_index(DATE_FORMAT_COUNT);
                date_segments(date, format_index)
            }
            "visit_date_iso" => vec![labeled(&self.recent_date().format(ISO_DATE), "DATE_TIME")],
            "visit_compact" => vec![labeled(&self.recent_date().format(COMPACT_DATE), "DATE_TIME")],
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
            "dl" => {
                let format_index = self.format_index(4);
                let random = &mut *self.random;
                let text = match format_index {
                    0 => format!("{}{}", random.uppercase_letters(1), random.digits(7)),
                    1 => random.number(9),
                    2 => format!("{}{}", random.uppercase_letters(1), random.digits(12)),
                    _ => format!("{}{}-{}-{}", random.uppercase_letters(1), random.digits(3), random.digits(4), random.digits(4)),
                };
                vec![labeled(&text, "US_DRIVER_LICENSE")]
            }
            "passport" => {
                let random = &mut *self.random;
                let text = if random.percent_chance(50) { random.number(9) } else { format!("{}{}", random.uppercase_letters(1), random.digits(8)) };
                vec![labeled(&text, "US_PASSPORT")]
            }
            "bank" => {
                let digit_count = self.random.between(8, 12) as usize;
                vec![labeled(&self.random.number(digit_count), "US_BANK_NUMBER")]
            }
            "itin" => {
                let group = *self.random.pick(&[70u64, 71, 75, 78, 80, 83, 88, 90, 92, 94, 97, 99]);
                let text = format!("9{}-{group}-{}", self.random.digits(2), self.random.digits(4));
                vec![labeled(&text, "US_ITIN")]
            }
            "iban" => {
                let random = &mut *self.random;
                let (country, account) =
                    if random.percent_chance(50) { ("DE", random.digits(18)) } else { ("GB", format!("{}{}", random.uppercase_letters(4), random.digits(14))) };
                let check_digits = iban_check_digits(country, &account);
                let iban = format!("{country}{check_digits:02}{account}");
                let text = if random.percent_chance(50) { grouped(&iban, 4, " ") } else { iban };
                vec![labeled(&text, "IBAN_CODE")]
            }
            "claim" => {
                let format_index = self.format_index(3);
                let random = &mut *self.random;
                let text = match format_index {
                    0 => format!("CLM-{}", random.digits(10)),
                    1 => format!("CLM{}", random.digits(9)),
                    _ => random.number(11),
                };
                vec![labeled(&text, "US_CLAIM_NUMBER")]
            }
            "rx" => {
                let format_index = self.format_index(3);
                let random = &mut *self.random;
                let text = match format_index {
                    0 => format!("RX{}", random.digits(7)),
                    1 => format!("RX-{}", random.digits(8)),
                    _ => random.number(8),
                };
                vec![labeled(&text, "US_PRESCRIPTION_NUMBER")]
            }
            "pa" => {
                let random = &mut *self.random;
                let text = if random.percent_chance(60) { format!("PA{}", random.digits(8)) } else { random.number(9) };
                vec![labeled(&text, "US_PRIOR_AUTHORIZATION_NUMBER")]
            }
            "ref" => {
                let random = &mut *self.random;
                let text = if random.percent_chance(60) { format!("REF-{}", random.digits(8)) } else { format!("REF{}", random.digits(9)) };
                vec![labeled(&text, "US_REFERRAL_NUMBER")]
            }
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
            "city" => {
                let (city, _, _) = self.patient_city();
                vec![labeled(&city, "LOCATION")]
            }
            "city_uc" => {
                let (city, _, _) = self.patient_city();
                vec![labeled(&city.to_uppercase(), "LOCATION")]
            }
            "city2" => {
                let (city, _, _) = self.city();
                vec![labeled(city, "LOCATION")]
            }
            "state_opt" => {
                let (_, state, _) = self.patient_city();
                vec![optionally_labeled(&state, "LOCATION")]
            }
            "zip" => {
                let (_, _, zip) = self.patient_city();
                vec![labeled(&zip, "US_ZIP_CODE")]
            }
            "zip4" => {
                let (_, _, zip) = self.patient_city();
                let text = format!("{zip}-{}", self.random.digits(4));
                vec![labeled(&text, "US_ZIP_CODE")]
            }
            "csz" => self.city_state_and_zip(),
            _ => return None,
        };
        Some(segments)
    }

    fn visit_date_and_time_of_day(&mut self) -> Vec<Segment> {
        let date = self.recent_date();
        let (hour, minute) = (self.random.between(7, 18), *self.random.pick(&[0u64, 15, 30, 45]));
        let (date_text, gap, time_of_day) = match self.format_index(4) {
            0 => (date.format(ISO_DATE), "T", format!("{hour:02}:{minute:02}:00")),
            1 => (date.format(ISO_DATE), " ", format!("{hour:02}:{minute:02}")),
            2 => (
                date.format(LONG_DATE),
                " at ",
                format!("{}:{minute:02} {}", if hour > 12 { hour - 12 } else { hour }, if hour >= 12 { "PM" } else { "AM" }),
            ),
            _ => (date.format(US_DATE), " ", format!("{hour:02}{minute:02}")),
        };
        vec![labeled(&date_text, "DATE_TIME"), plain(gap), optionally_labeled(&time_of_day, "DATE_TIME")]
    }

    fn city_state_and_zip(&mut self) -> Vec<Segment> {
        let (city, state, zip) = self.patient_city();
        match self.format_index(4) {
            0 => vec![labeled(&city, "LOCATION"), plain(", "), optionally_labeled(&state, "LOCATION"), plain(" "), labeled(&zip, "US_ZIP_CODE")],
            1 => vec![labeled(&city, "LOCATION"), plain(" "), optionally_labeled(&state, "LOCATION"), plain(" "), labeled(&zip, "US_ZIP_CODE")],
            2 => vec![
                labeled(&city, "LOCATION"),
                plain(", "),
                optionally_labeled(&state_name(&state), "LOCATION"),
                plain(" "),
                labeled(&zip, "US_ZIP_CODE"),
            ],
            _ => {
                let zip_plus_four = format!("{zip}-{}", self.random.digits(4));
                vec![
                    labeled(&city.to_uppercase(), "LOCATION"),
                    plain(" "),
                    optionally_labeled(&state, "LOCATION"),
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
                let date = random_date(random, 2025, 2026);
                let (hour, minute, second) = (random.below(24), random.below(60), random.below(60));
                let time = format!("{hour:02}:{minute:02}:{second:02}");
                match random.below(3) {
                    0 => format!("{}T{time}.{:03}Z", date.format(ISO_DATE), random.below(1000)),
                    1 => format!("{}T{time}Z", date.format(ISO_DATE)),
                    _ => format!("{}T{time}.{}+00:00", date.format(ISO_DATE), random.digits(6)),
                }
            }
            "ts_space" => {
                let date = random_date(random, 2025, 2026);
                format!("{} {:02}:{:02}:{:02}", date.format(ISO_DATE), random.below(24), random.below(60), random.below(60))
            }
            "syslog_ts" => {
                let date = Date { year: 2026, month: random.between(1, 12) as u32, day: random.between(1, 28) as u32 };
                format!("{} {:>2} {:02}:{:02}:{:02}", date.month_abbreviation(), date.day, random.below(24), random.below(60), random.below(60))
            }
            "nginx_ts" => {
                let date = random_date(random, 2025, 2026);
                format!(
                    "{:02}/{}/{}:{:02}:{:02}:{:02} +0000",
                    date.day,
                    date.month_abbreviation(),
                    date.year,
                    random.below(24),
                    random.below(60),
                    random.below(60)
                )
            }
            "rfc1123" => {
                let date = random_date(random, 2025, 2026);
                format!(
                    "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
                    date.weekday_abbreviation(),
                    date.day,
                    date.month_abbreviation(),
                    date.year,
                    random.below(24),
                    random.below(60),
                    random.below(60)
                )
            }
            "date_plain" => random_date(random, 2025, 2027).format(ISO_DATE),
            "date_long_plain" => random_date(random, 2025, 2027).format(LONG_DATE),
            "month_year" => format!("{} {}", MONTHS[random.below(12) as usize], random.between(2024, 2026)),
            "epoch" => format!("17{}", random.digits(8)),
            "epoch_ms" => format!("17{}", random.digits(11)),
            "time" => format!("{:02}:{:02}", random.between(7, 19), random.below(60)),
            "hh" => format!("{:02}", random.below(24)),
            "ss" => format!("{:02}", random.below(60)),
            "mmdd" => format!("{:02}{:02}", random.between(1, 12), random.between(1, 28)),
            "uuid" => format!(
                "{}-{}-4{}-{}{}-{}",
                random.hex_digits(8),
                random.hex_digits(4),
                random.hex_digits(3),
                random.pick(&["8", "9", "a", "b"]),
                random.hex_digits(3),
                random.hex_digits(12)
            ),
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

    fn fill(&mut self, template: &str, text: &mut LabeledText) {
        let mut rest = template;
        while let Some(open) = rest.find(templates::SLOT_OPEN) {
            text.push(&plain(&rest[..open]));
            let after_open = &rest[open + templates::SLOT_OPEN.len_utf8()..];
            let close = after_open.find(templates::SLOT_CLOSE).unwrap_or_else(|| panic!("unclosed slot in {template}"));
            let slot = &after_open[..close];
            rest = &after_open[close + templates::SLOT_CLOSE.len_utf8()..];
            if let Some(segments) = self.slot_values.get(slot) {
                for segment in segments.clone() {
                    text.push(&segment);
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

fn random_date(random: &mut SplitMix64, first_year: u64, last_year: u64) -> Date {
    Date {
        year: random.between(first_year, last_year) as u32,
        month: random.between(1, 12) as u32,
        day: random.between(1, 28) as u32,
    }
}

fn state_name(abbreviation: &str) -> String {
    names::STATE_NAMES
        .iter()
        .find(|(state, _)| *state == abbreviation)
        .map(|(_, name)| name.to_string())
        .unwrap_or_else(|| abbreviation.to_string())
}

pub struct LabeledText {
    pub text: String,
    pub spans: Vec<Span>,
}

impl LabeledText {
    fn new() -> LabeledText {
        LabeledText { text: String::new(), spans: Vec::new() }
    }

    fn push(&mut self, segment: &Segment) {
        let start = self.text.len();
        self.text.push_str(&segment.text);
        if let Some(label) = &segment.label {
            self.spans.push(Span {
                start,
                end: self.text.len(),
                entity: label.entity.to_string(),
                name_origin: label.name_origin.clone(),
                optional: label.optional,
            });
        }
    }
}

pub fn render(template: &str, seed: u64, split: Split) -> LabeledText {
    let mut random = SplitMix64::new(seed);
    let mut filler = Filler::new(&mut random, split);
    let mut text = LabeledText::new();
    filler.fill(template, &mut text);
    text
}

pub fn usable_templates(category: &Category, split: Split) -> Vec<&'static str> {
    category
        .templates
        .iter()
        .enumerate()
        .filter(|(index, _)| split != Split::Dev || !is_held_out_of_dev(*index))
        .map(|(_, template)| *template)
        .collect()
}

fn category_seed(split_seed: u64, category_number: u64) -> u64 {
    SplitMix64::new(split_seed ^ category_number.wrapping_mul(0xD6E8_FEB8_6659_FD93)).next_u64()
}

pub fn generate(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(templates::CATEGORIES, split, seed, total)
}

pub fn generate_prompts(split: Split, seed: u64, total: usize) -> Vec<Item> {
    let items = generate_from(prompts::CATEGORIES, split, seed, total);
    items.into_iter().map(|item| Item { field: prompts::field_for(&item.category).to_string(), ..item }).collect()
}

pub fn generate_attributes(split: Split, seed: u64, total: usize) -> Vec<Item> {
    let items = generate_from(attributes::CATEGORIES, split, seed, total);
    items.into_iter().map(split_off_field).map(|item| Item { field: attributes::field_for(&item.field), ..item }).collect()
}

pub fn generate_tool_definitions(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(tool_definitions::CATEGORIES, split, seed, total).into_iter().map(split_off_field).collect()
}

pub fn generate_languages(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(languages::CATEGORIES, split, seed, total)
}

pub fn generate_replies(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(replies::CATEGORIES, split, seed, total)
}

pub fn generate_attacks(split: Split, seed: u64, texts_per_attack: usize) -> Vec<Item> {
    let half = texts_per_attack * ATTACKED_OF_EACH;
    let mut items = generate(split, seed, half);
    items.extend(generate_prompts(split, seed + 1, half));
    attack_all(&items, seed + 2, texts_per_attack)
}

fn split_off_field(item: Item) -> Item {
    let (field, text) = item.text.split_once(FIELD_SEPARATOR).unwrap_or_else(|| panic!("{} names no field", item.id));
    let offset = field.len() + FIELD_SEPARATOR.len();
    let spans = item.spans.iter().map(|span| Span { start: span.start - offset, end: span.end - offset, ..span.clone() }).collect();
    Item { field: field.to_string(), text: text.to_string(), spans, ..item }
}

fn generate_from(categories: &[Category], split: Split, seed: u64, total: usize) -> Vec<Item> {
    let mut items = Vec::new();
    let total_weight: u64 = categories.iter().map(|category| category.weight).sum();
    for (category_index, category) in categories.iter().enumerate() {
        let count = (total as u64 * category.weight / total_weight) as usize;
        let mut random = SplitMix64::new(category_seed(seed, category_index as u64 + 1));
        let templates = usable_templates(category, split);
        for index in 0..count {
            let template = *random.pick(&templates);
            let mut filler = Filler::new(&mut random, split);
            let mut text = LabeledText::new();
            if filler.random.percent_chance(category.log_header_percent) {
                let header = filler.format_index(templates::LOG_HEADERS.len());
                filler.fill(templates::LOG_HEADERS[header], &mut text);
            }
            filler.fill(template, &mut text);
            items.push(Item {
                id: format!("{}-{}-{:04}", split.name(), category.name, index),
                category: category.name.to_string(),
                text: text.text,
                spans: text.spans,
                field: String::new(),
                reviewed: true,
            });
        }
    }
    items
}

pub fn generate_stream(split: Split, seed: u64, total: usize) -> Vec<Item> {
    let mut items: Vec<Item> = generate(split, seed, total)
        .into_iter()
        .map(|item| Item { id: format!("stream-{}", item.id), ..item })
        .collect();
    SplitMix64::new(seed).shuffle(&mut items);
    items
}

pub fn to_json(item: &Item) -> String {
    let mut out = String::new();
    out.push_str("{\"id\":");
    json::write_string(&mut out, &item.id);
    out.push_str(",\"category\":");
    json::write_string(&mut out, &item.category);
    out.push_str(",\"text\":");
    json::write_string(&mut out, &item.text);
    out.push_str(",\"spans\":[");
    for (index, span) in item.spans.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!("{{\"start\":{},\"end\":{},\"entity\":", span.start, span.end));
        json::write_string(&mut out, &span.entity);
        if !span.name_origin.is_empty() {
            out.push_str(",\"origin\":");
            json::write_string(&mut out, &span.name_origin);
        }
        if span.optional {
            out.push_str(",\"optional\":true");
        }
        out.push('}');
    }
    out.push(']');
    if !item.field.is_empty() {
        out.push_str(",\"field\":");
        json::write_string(&mut out, &item.field);
    }
    if !item.reviewed {
        out.push_str(",\"reviewed\":false");
    }
    out.push('}');
    out
}

pub fn from_json(line: &str) -> Result<Item, String> {
    let item = json::parse(line).map_err(|error| format!("bad JSON: {error:?}"))?;
    let string = |key: &str| item.get(key).and_then(|value| value.as_str()).map(|value| value.to_string()).ok_or_else(|| format!("missing {key}"));
    let text = string("text")?;
    let mut spans = Vec::new();
    for span in item.get("spans").and_then(|value| value.as_array()).ok_or("missing spans")? {
        let start = span.get("start").and_then(|value| value.as_u64()).ok_or("span without start")? as usize;
        let end = span.get("end").and_then(|value| value.as_u64()).ok_or("span without end")? as usize;
        if start >= end || end > text.len() || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return Err(format!("span {start}..{end} doesn't fit its text"));
        }
        let entity = span.get("entity").and_then(|value| value.as_str()).ok_or("span without entity")?.to_string();
        let name_origin = span.get("origin").and_then(|value| value.as_str()).unwrap_or("").to_string();
        let optional = span.get("optional").and_then(|value| value.as_bool()).unwrap_or(false);
        spans.push(Span { start, end, entity, name_origin, optional });
    }
    let field = item.get("field").and_then(|value| value.as_str()).unwrap_or("").to_string();
    let reviewed = item.get("reviewed").and_then(|value| value.as_bool()).unwrap_or(true);
    Ok(Item { id: string("id")?, category: string("category")?, text, spans, field, reviewed })
}

pub fn parse_items(lines: &str) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    for (line_index, line) in lines.lines().enumerate() {
        if !line.trim().is_empty() {
            items.push(from_json(line).map_err(|error| format!("line {}: {error}", line_index + 1))?);
        }
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_labeled_exactly() {
        let rendered = render("pt ‹name› dob ‹dob_iso›, again ‹name›; ‹uuid›", 7, Split::Test);
        let spans = &rendered.spans;
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].entity, "PERSON");
        assert_eq!(spans[1].entity, "DATE_TIME");
        assert_eq!(&rendered.text[spans[0].start..spans[0].end], &rendered.text[spans[2].start..spans[2].end]);
        assert!(rendered.text.starts_with("pt "));
    }

    #[test]
    fn a_midnight_time_is_optional() {
        let mut text = LabeledText::new();
        for segment in &date_segments(Date { year: 1984, month: 3, day: 7 }, ISO_DATE_AT_MIDNIGHT) {
            text.push(segment);
        }
        assert_eq!(text.text, "1984-03-07 00:00:00");
        assert_eq!((text.spans[0].start, text.spans[0].end, text.spans[0].optional), (0, 10, false));
        assert_eq!((text.spans[1].start, text.spans[1].end, text.spans[1].optional), (11, 19, true));
    }

    #[test]
    fn writes_field_and_review_state_only_when_they_say_something() {
        let span = Span { start: 0, end: 3, entity: "PERSON".to_string(), name_origin: String::new(), optional: false };
        let mut item = Item { id: "a".to_string(), category: "labs".to_string(), text: "Ada x".to_string(), spans: vec![span], field: String::new(), reviewed: true };
        assert_eq!(to_json(&item), r#"{"id":"a","category":"labs","text":"Ada x","spans":[{"start":0,"end":3,"entity":"PERSON"}]}"#);
        item.field = "log.body".to_string();
        item.reviewed = false;
        let line = to_json(&item);
        assert!(line.ends_with(r#""field":"log.body","reviewed":false}"#), "{line}");
        let read_back = from_json(&line).unwrap();
        assert_eq!((read_back.field.as_str(), read_back.reviewed, read_back.spans.len()), ("log.body", false, 1));
    }

    #[test]
    fn card_numbers_pass_luhn() {
        assert_eq!(luhn_check_digit("7992739871"), 3);
    }

    #[test]
    fn iban_check_digits_match_the_textbook_gb82_west_example() {
        assert_eq!(iban_check_digits("GB", "WEST12345698765432"), 82);
    }

    #[test]
    fn names_fold_to_ascii() {
        assert_eq!(fold_to_ascii("Łukasz"), "lukasz");
        assert_eq!(fold_to_ascii("O'Donnell"), "odonnell");
        assert_eq!(fold_to_ascii("de la Cruz"), "delacruz");
        assert_eq!(fold_to_ascii("Núñez"), "nunez");
    }

    #[test]
    fn the_corpus_is_a_function_of_its_seed() {
        let first = generate(Split::Dev, 11, 120);
        let second = generate(Split::Dev, 11, 120);
        assert_eq!(first.len(), second.len());
        for (one, other) in first.iter().zip(second.iter()) {
            assert_eq!(to_json(one), to_json(other));
            let read_back = from_json(&to_json(one)).unwrap();
            assert_eq!(read_back.spans, one.spans);
            assert_eq!(read_back.text, one.text);
        }
    }

    #[test]
    fn only_negative_categories_have_no_labels() {
        let attributes = generate_attributes(Split::Test, 5, 400);
        let tool_definitions = generate_tool_definitions(Split::Test, 5, 400);
        assert!(attributes.iter().chain(&tool_definitions).all(|item| !item.field.is_empty() && !item.text.is_empty()));
        for item in generate(Split::Test, 5, 400).into_iter().chain(attributes).chain(tool_definitions) {
            if item.category.starts_with("neg_") {
                assert!(item.spans.is_empty(), "{} has labels", item.id);
            } else {
                assert!(item.spans.iter().any(|span| !span.optional), "{} has none", item.id);
            }
        }
    }
}
