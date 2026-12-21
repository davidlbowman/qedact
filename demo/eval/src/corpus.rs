//! The labeled corpus: texts that look like accidental logging, each with the exact byte span and
//! entity of every PHI or PII value in it. A text is a template from `templates`, its slots filled
//! with invented values. The labels come from the filling, so they are exact by construction.
//!
//! Dev and test come from the same generator with different seeds. Test also has templates and
//! value formats that dev never sees: every fourth template of a category, and every fourth format
//! of a value, so tuning on dev isn't tuning on test.

use std::collections::BTreeMap;

use crate::names::{self, Origin};
use crate::rng::{mix, Rng};
use crate::templates::{self, Category};

/// A labeled value, in byte offsets.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub entity: String,
    /// For names, the group the name was drawn from, such as `east_asian` or `script:greek`.
    pub origin: String,
    /// A span that needn't be redacted, but whose redaction isn't a false alarm either: a state
    /// next to a city, which HIPAA doesn't count as an identifier.
    pub optional: bool,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub category: String,
    pub text: String,
    pub spans: Vec<Span>,
}

/// Which split a text is for. Test sees every template and format; dev, three in four.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Split {
    Dev,
    Test,
}

impl Split {
    pub fn name(self) -> &'static str {
        match self {
            Split::Dev => "dev",
            Split::Test => "test",
        }
    }
}

#[derive(Clone)]
struct Label {
    entity: &'static str,
    origin: String,
    optional: bool,
}

#[derive(Clone)]
struct Seg {
    text: String,
    label: Option<Label>,
}

fn plain(s: &str) -> Seg {
    Seg { text: s.to_string(), label: None }
}

fn phi(s: &str, entity: &'static str) -> Seg {
    Seg { text: s.to_string(), label: Some(Label { entity, origin: String::new(), optional: false }) }
}

fn named(s: &str, origin: &str) -> Seg {
    Seg { text: s.to_string(), label: Some(Label { entity: "PERSON", origin: origin.to_string(), optional: false }) }
}

fn optional(s: &str, entity: &'static str) -> Seg {
    Seg { text: s.to_string(), label: Some(Label { entity, origin: String::new(), optional: true }) }
}

/// One invented person.
#[derive(Clone)]
struct Person {
    first: String,
    last: String,
    middle: char,
    origin: &'static str,
    family_first: bool,
}

impl Person {
    fn full(&self) -> String {
        if self.family_first {
            format!("{} {}", self.last, self.first)
        } else {
            format!("{} {}", self.first, self.last)
        }
    }
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

#[derive(Clone, Copy)]
struct Date {
    y: u32,
    m: u32,
    d: u32,
}

impl Date {
    fn mon(self) -> &'static str {
        &MONTHS[self.m as usize - 1][..3]
    }

    fn weekday(self) -> &'static str {
        // Sakamoto's method.
        let t = [0u32, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let y = if self.m < 3 { self.y - 1 } else { self.y };
        WEEKDAYS[((y + y / 4 - y / 100 + y / 400 + t[self.m as usize - 1] + self.d) % 7) as usize]
    }

    fn ordinal(self) -> String {
        let suffix = match self.d {
            1 | 21 | 31 => "st",
            2 | 22 => "nd",
            3 | 23 => "rd",
            _ => "th",
        };
        format!("{}{suffix}", self.d)
    }

    /// The date in one of the ways dates of birth and of service get written. The formats past
    /// every fourth are held out of dev.
    fn format(self, f: usize) -> String {
        let Date { y, m, d } = self;
        match f {
            0 => format!("{y}-{m:02}-{d:02}"),
            1 => format!("{m:02}/{d:02}/{y}"),
            2 => format!("{m}/{d}/{y}"),
            3 => format!("{d} {} {y}", self.mon().to_uppercase()),
            4 => format!("{} {d}, {y}", MONTHS[m as usize - 1]),
            5 => format!("{d:02}-{}-{y}", self.mon()),
            6 => format!("{} {d} {y}", self.mon()),
            7 => format!("{y}{m:02}{d:02}"),
            8 => format!("{d:02}.{m:02}.{y}"),
            9 => format!("{m}/{d}/{:02}", y % 100),
            10 => format!("{y}/{m:02}/{d:02}"),
            11 => format!("{} {}, {y}", MONTHS[m as usize - 1], self.ordinal()),
            12 => format!("{y}-{m:02}-{d:02}T00:00:00Z"),
            13 => format!("{} {d:02}, {y}", self.mon()),
            14 => format!("{y}-{m:02}-{d:02} 00:00:00"),
            _ => format!("{d:02}.{m:02}.{:02}", y % 100),
        }
    }
}
const DATE_FORMATS: usize = 16;

/// A date in format `f`, as segments: a date written with a midnight time, as a serialized date
/// of birth is, has only its date labeled, and the time optional.
fn date_segs(d: Date, f: usize) -> Vec<Seg> {
    match f {
        12 => vec![phi(&d.format(0), "DATE_TIME"), plain("T"), optional("00:00:00Z", "DATE_TIME")],
        14 => vec![phi(&d.format(0), "DATE_TIME"), plain(" "), optional("00:00:00", "DATE_TIME")],
        _ => vec![phi(&d.format(f), "DATE_TIME")],
    }
}

/// Folds a name to the ASCII a username or an email address would use.
fn fold(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let r = match c {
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
            c if c.is_ascii_alphanumeric() => {
                out.push(c.to_ascii_lowercase());
                continue;
            }
            _ => "",
        };
        out.push_str(r);
    }
    out
}

fn upper(s: &str) -> String {
    s.to_uppercase()
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

fn initial(s: &str) -> String {
    s.chars().next().map(|c| c.to_string()).unwrap_or_default()
}

/// Luhn's check digit for `digits`, which the check digit will follow.
fn luhn_digit(digits: &str) -> u32 {
    let mut sum = 0;
    for (i, c) in digits.bytes().rev().enumerate() {
        let mut v = (c - b'0') as u32;
        if i % 2 == 0 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    (10 - sum % 10) % 10
}

/// The mod-97 check digits of an IBAN with this country and the rest of its number.
fn iban_check(country: &str, rest: &str) -> u32 {
    let mut digits = String::new();
    for c in rest.chars().chain(country.chars()) {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            digits.push_str(&((c as u32) - ('A' as u32) + 10).to_string());
        }
    }
    digits.push_str("00");
    let mut m: u64 = 0;
    for b in digits.bytes() {
        m = (m * 10 + (b - b'0') as u64) % 97;
    }
    98 - m as u32
}

fn grouped(s: &str, size: usize, sep: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && i % size == 0 {
            out.push_str(sep);
        }
        out.push(*c);
    }
    out
}

/// Fills one text's slots. A PHI slot gives the same value each time it appears in a text, so a
/// template can name a patient twice.
struct Filler<'a> {
    rng: &'a mut Rng,
    split: Split,
    people: BTreeMap<&'static str, Person>,
    cache: BTreeMap<String, Vec<Seg>>,
    birth: Option<Date>,
}

impl<'a> Filler<'a> {
    /// A format index out of `n`: any of them for test, and for dev, not those at every fourth.
    fn format(&mut self, n: usize) -> usize {
        match self.split {
            Split::Test => self.rng.below(n as u64) as usize,
            Split::Dev => {
                let allowed: Vec<usize> = (0..n).filter(|i| n < 4 || i % 4 != 3).collect();
                *self.rng.pick(&allowed)
            }
        }
    }

    fn origin(&mut self) -> &'static Origin {
        let total: u64 = names::ORIGINS.iter().map(|o| o.weight).sum();
        let mut at = self.rng.below(total);
        for o in names::ORIGINS {
            if at < o.weight {
                return o;
            }
            at -= o.weight;
        }
        &names::ORIGINS[0]
    }

    fn new_person(&mut self, kind: &str) -> Person {
        let o = self.origin();
        let first = self.rng.pick(o.first).to_string();
        let mut last = self.rng.pick(o.last).to_string();
        match kind {
            "apostrophe" => last = self.rng.pick(&["O'Donnell", "O'Connor", "N'Diaye", "O'Sullivan", "D'Souza", "D'Angelo", "Dell'Aquila", "O'Neal", "D'Amico", "Ma'afu"]).to_string(),
            "hyphen" => {
                let other = self.rng.pick(o.last).to_string();
                if other != last && !last.contains('-') {
                    last = format!("{last}-{other}");
                } else {
                    last = format!("{last}-{}", self.rng.pick(&["Reyes", "Okoro", "Lindgren", "Tanabe", "Marsh"]));
                }
            }
            _ => {
                if o.name == "hispanic" && self.rng.chance(25) {
                    let other = self.rng.pick(o.last).to_string();
                    if other != last {
                        last = format!("{last} {other}");
                    }
                } else if self.rng.chance(5) && !last.contains('-') {
                    let other = self.rng.pick(o.last).to_string();
                    if other != last {
                        last = format!("{last}-{other}");
                    }
                }
            }
        }
        let middle = (b'A' + self.rng.below(26) as u8) as char;
        let family_first = self.rng.chance(o.family_first);
        Person { first, last, middle, origin: o.name, family_first }
    }

    fn person(&mut self, who: &'static str) -> Person {
        if let Some(p) = self.people.get(who) {
            return p.clone();
        }
        let kind = match who {
            "pa" => "apostrophe",
            "ph" => "hyphen",
            _ => "plain",
        };
        let p = self.new_person(kind);
        self.people.insert(who, p.clone());
        p
    }

    fn username(&mut self, p: &Person) -> String {
        let f = fold(&p.first);
        let l = fold(&p.last);
        let fi = initial(&f);
        let n = self.rng.range(1, 99);
        match self.format(10) {
            0 => format!("{fi}{l}"),
            1 => format!("{f}.{l}"),
            2 => format!("{f}_{l}"),
            3 => format!("{l}{fi}"),
            4 => format!("{f}{}", initial(&l)),
            5 => format!("{f}.{l}{n}"),
            6 => format!("{fi}.{l}"),
            7 => format!("{l}.{f}"),
            8 => format!("{f}{l}{n:02}"),
            _ => format!("{f}-{l}"),
        }
    }

    /// The patient's date of birth, the same however often a template writes it.
    fn dob(&mut self) -> Date {
        if let Some(d) = self.birth {
            return d;
        }
        let d = self.new_dob();
        self.birth = Some(d);
        d
    }

    fn new_dob(&mut self) -> Date {
        Date { y: self.rng.range(1931, 2019) as u32, m: self.rng.range(1, 12) as u32, d: self.rng.range(1, 28) as u32 }
    }

    fn recent(&mut self) -> Date {
        Date { y: self.rng.range(2023, 2026) as u32, m: self.rng.range(1, 12) as u32, d: self.rng.range(1, 28) as u32 }
    }

    fn phone(&mut self) -> String {
        let area = self.rng.pick(names::AREA_CODES).to_string();
        let line = format!("01{:02}", self.rng.below(100));
        match self.format(12) {
            0 => format!("({area}) 555-{line}"),
            1 => format!("{area}-555-{line}"),
            2 => format!("{area}.555.{line}"),
            3 => format!("+1 {area} 555 {line}"),
            4 => format!("+1-{area}-555-{line}"),
            5 => format!("{area}555{line}"),
            6 => format!("+1{area}555{line}"),
            7 => format!("1 ({area}) 555-{line}"),
            8 => format!("{area} 555 {line}"),
            9 => format!("+44 20 7946 0{}", self.rng.digits(3)),
            10 => format!("({area})555-{line}"),
            _ => format!("555-{line}"),
        }
    }

    fn ssn(&mut self) -> String {
        let mut area = self.rng.range(1, 899);
        if area == 666 {
            area = 667;
        }
        let group = self.rng.range(1, 99);
        let serial = self.rng.range(1, 9999);
        let f = if self.rng.chance(60) { 0 } else { self.format(4) };
        match f {
            0 => format!("{area:03}-{group:02}-{serial:04}"),
            1 => format!("{area:03}{group:02}{serial:04}"),
            2 => format!("{area:03} {group:02} {serial:04}"),
            _ => format!("{area:03}.{group:02}.{serial:04}"),
        }
    }

    fn mrn(&mut self) -> String {
        match self.format(12) {
            0 => self.rng.digits(8),
            1 => self.rng.number(7),
            2 => format!("E{}", self.rng.digits(7)),
            3 => self.rng.number(10),
            4 => format!("MR{}", self.rng.digits(6)),
            5 => format!("{}{}-{}", self.rng.letters(1), self.rng.digits(2), self.rng.digits(5)),
            6 => format!("{}-{}", self.rng.digits(4), self.rng.digits(4)),
            7 => format!("MRN{}", self.rng.digits(7)),
            8 => self.rng.number(9),
            9 => format!("H{}", self.rng.digits(8)),
            10 => format!("PT{}", self.rng.digits(7)),
            _ => format!("{}-{}-{}", self.rng.digits(1), self.rng.digits(3), self.rng.digits(3)),
        }
    }

    fn member(&mut self) -> String {
        match self.format(8) {
            0 => format!("{}{}", self.rng.letters(3), self.rng.digits(9)),
            1 => format!("MBR{}", self.rng.digits(8)),
            2 => format!("U{}01", self.rng.digits(9)),
            3 => format!("{}{}-01", self.rng.letters(3), self.rng.digits(8)),
            4 => format!("H{}", self.rng.digits(10)),
            5 => format!("{}{}{}", self.rng.letters(3), self.rng.digits(6), self.rng.letters(1)),
            6 => format!("{}-{}", self.rng.letters(2), self.rng.digits(8)),
            _ => format!("{}W{}", self.rng.letters(3), self.rng.digits(8)),
        }
    }

    fn mbi(&mut self) -> String {
        let a = b"ACDEFGHJKMNPQRTUVWXY";
        let an = b"0123456789ACDEFGHJKMNPQRTUVWXY";
        let mut s = String::new();
        for (i, kind) in "NAxNAxNAANN".chars().enumerate() {
            let c = match kind {
                'N' => {
                    if i == 0 {
                        (b'1' + self.rng.below(9) as u8) as char
                    } else {
                        (b'0' + self.rng.below(10) as u8) as char
                    }
                }
                'A' => a[self.rng.below(a.len() as u64) as usize] as char,
                _ => an[self.rng.below(an.len() as u64) as usize] as char,
            };
            s.push(c);
        }
        if self.rng.chance(40) {
            format!("{}-{}-{}", &s[0..4], &s[4..7], &s[7..])
        } else {
            s
        }
    }

    fn card(&mut self) -> String {
        let (prefix, len) = *self.rng.pick(&[("4", 16usize), ("4", 16), ("51", 16), ("53", 16), ("55", 16), ("37", 15), ("6011", 16)]);
        let mut body = prefix.to_string();
        body.push_str(&self.rng.digits(len - prefix.len() - 1));
        let check = luhn_digit(&body);
        body.push_str(&check.to_string());
        match self.format(4) {
            0 | 3 => body,
            f => {
                let sep = if f == 1 { " " } else { "-" };
                if len == 15 {
                    format!("{}{sep}{}{sep}{}", &body[0..4], &body[4..10], &body[10..])
                } else {
                    grouped(&body, 4, sep)
                }
            }
        }
    }

    fn ip(&mut self) -> String {
        match self.format(6) {
            0 => format!("192.0.2.{}", self.rng.range(1, 254)),
            1 => format!("198.51.100.{}", self.rng.range(1, 254)),
            2 => format!("203.0.113.{}", self.rng.range(1, 254)),
            3 => format!("2001:db8:{}::{}", self.rng.hex(4), self.rng.hex(3)),
            4 => format!("2001:db8:{}:{}:{}:{}:{}:{}", self.rng.hex(4), self.rng.hex(4), self.rng.hex(4), self.rng.hex(4), self.rng.hex(4), self.rng.hex(4)),
            _ => format!("::ffff:203.0.113.{}", self.rng.range(1, 254)),
        }
    }

    fn street(&mut self, unit: bool) -> String {
        let num = self.rng.range(1, 19999);
        let dir = if self.rng.chance(25) { format!("{} ", self.rng.pick(names::DIRECTIONS)) } else { String::new() };
        let name = self.rng.pick(names::STREET_NAMES);
        let suffix = self.rng.pick(names::STREET_SUFFIXES);
        let mut s = format!("{num} {dir}{name} {suffix}");
        if unit {
            let u = match self.rng.below(4) {
                0 => format!(" Apt {}{}", self.rng.range(1, 30), self.rng.pick(&["A", "B", "C", ""])),
                1 => format!(" Unit {}", self.rng.range(1, 400)),
                2 => format!(" #{}", self.rng.range(100, 999)),
                _ => format!(" Suite {}", self.rng.range(100, 950)),
            };
            s.push_str(&u);
        }
        s
    }

    fn city(&mut self) -> (&'static str, &'static str, String) {
        let (city, state, zip3) = *self.rng.pick(names::CITIES);
        (city, state, format!("{zip3:03}{:02}", self.rng.below(100)))
    }

    fn cached_city(&mut self) -> (String, String, String) {
        if let Some(segs) = self.cache.get("__city") {
            return (segs[0].text.clone(), segs[1].text.clone(), segs[2].text.clone());
        }
        let (c, s, z) = self.city();
        self.cache.insert("__city".to_string(), vec![plain(c), plain(s), plain(&z)]);
        (c.to_string(), s.to_string(), z)
    }

    fn state_name(abbr: &str) -> String {
        names::STATE_NAMES.iter().find(|(a, _)| *a == abbr).map(|(_, n)| n.to_string()).unwrap_or_else(|| abbr.to_string())
    }

    /// The segments a PHI slot gives, or None if `name` isn't a PHI slot.
    fn phi_slot(&mut self, name: &str) -> Option<Vec<Seg>> {
        let segs = match name {
            "name" | "first" | "last" | "name_lc" | "first_lc" | "last_lc" | "name_uc" | "last_uc" | "last_first"
            | "last_first_uc" | "last_init" | "init_last" | "first_init" | "first_mi_last" | "user" | "email"
            | "email_urlenc" | "name_plus" | "name_pct" | "user_path" => {
                let p = self.person("p");
                self.person_slot(&p, name)
            }
            "q_name" | "q_first" | "q_last" | "q_init_last" => {
                let p = self.person("q");
                self.person_slot(&p, &name[2..])
            }
            "r_name" | "r_first" => {
                let p = self.person("r");
                self.person_slot(&p, &name[2..])
            }
            "dr_last" | "dr_name" | "dr_init_last" | "dr_first_init" => {
                let p = self.person("d");
                self.person_slot(&p, &name[3..])
            }
            "name_apos" | "last_apos" => {
                let p = self.person("pa");
                self.person_slot(&p, if name == "name_apos" { "name" } else { "last" })
            }
            "name_hyph" | "last_hyph" => {
                let p = self.person("ph");
                self.person_slot(&p, if name == "name_hyph" { "name" } else { "last" })
            }
            "native" => {
                let (n, script) = *self.rng.pick(names::NATIVE);
                vec![named(n, &format!("script:{script}"))]
            }
            "dob" => {
                let d = self.dob();
                let f = self.format(DATE_FORMATS);
                date_segs(d, f)
            }
            "dob_iso" => vec![phi(&self.dob().format(0), "DATE_TIME")],
            "dob_slash" => vec![phi(&self.dob().format(1), "DATE_TIME")],
            "dob_long" => {
                let d = self.dob();
                let f = *self.rng.pick(&[4usize, 11, 3, 13]);
                vec![phi(&d.format(f), "DATE_TIME")]
            }
            "dob_md" => {
                let d = self.dob();
                let s = if self.rng.chance(50) { format!("{} {}", MONTHS[d.m as usize - 1], d.d) } else { format!("{:02}/{:02}", d.m, d.d) };
                vec![phi(&s, "DATE_TIME")]
            }
            "visit_date" | "visit_date2" => {
                let d = self.recent();
                let f = self.format(DATE_FORMATS);
                date_segs(d, f)
            }
            "visit_date_iso" => vec![phi(&self.recent().format(0), "DATE_TIME")],
            "visit_compact" => vec![phi(&self.recent().format(7), "DATE_TIME")],
            "visit_dt" => {
                let d = self.recent();
                let (h, m) = (self.rng.range(7, 18), *self.rng.pick(&[0u64, 15, 30, 45]));
                // The date is PHI; the time of day alone isn't, but redacting it is no false alarm.
                let (date, gap, time) = match self.format(4) {
                    0 => (d.format(0), "T", format!("{h:02}:{m:02}:00")),
                    1 => (d.format(0), " ", format!("{h:02}:{m:02}")),
                    2 => (d.format(4), " at ", format!("{}:{m:02} {}", if h > 12 { h - 12 } else { h }, if h >= 12 { "PM" } else { "AM" })),
                    _ => (d.format(1), " ", format!("{h:02}{m:02}")),
                };
                vec![phi(&date, "DATE_TIME"), plain(gap), optional(&time, "DATE_TIME")]
            }
            "ssn" => vec![phi(&self.ssn(), "US_SSN")],
            "mrn" | "mrn2" => vec![phi(&self.mrn(), "MEDICAL_RECORD_NUMBER")],
            "member" => vec![phi(&self.member(), "US_HEALTH_INSURANCE_MEMBER_ID")],
            "mbi" => vec![phi(&self.mbi(), "US_MBI")],
            "phone" | "phone2" => vec![phi(&self.phone(), "PHONE_NUMBER")],
            "phone_e164" => {
                let s = format!("+1{}5550{}", self.rng.pick(names::AREA_CODES), self.rng.range(100, 199));
                vec![phi(&s, "PHONE_NUMBER")]
            }
            "cc" => vec![phi(&self.card(), "CREDIT_CARD")],
            "ip" => vec![phi(&self.ip(), "IP_ADDRESS")],
            "dl" => {
                let s = match self.format(4) {
                    0 => format!("{}{}", self.rng.letters(1), self.rng.digits(7)),
                    1 => self.rng.number(9),
                    2 => format!("{}{}", self.rng.letters(1), self.rng.digits(12)),
                    _ => format!("{}{}-{}-{}", self.rng.letters(1), self.rng.digits(3), self.rng.digits(4), self.rng.digits(4)),
                };
                vec![phi(&s, "US_DRIVER_LICENSE")]
            }
            "passport" => {
                let s = if self.rng.chance(50) { self.rng.number(9) } else { format!("{}{}", self.rng.letters(1), self.rng.digits(8)) };
                vec![phi(&s, "US_PASSPORT")]
            }
            "bank" => {
                let n = self.rng.range(8, 12) as usize;
                vec![phi(&self.rng.number(n), "US_BANK_NUMBER")]
            }
            "itin" => {
                let mid = *self.rng.pick(&[70u64, 71, 75, 78, 80, 83, 88, 90, 92, 94, 97, 99]);
                let s = format!("9{}-{mid}-{}", self.rng.digits(2), self.rng.digits(4));
                vec![phi(&s, "US_ITIN")]
            }
            "iban" => {
                let (country, rest) = if self.rng.chance(50) {
                    ("DE", self.rng.digits(18))
                } else {
                    ("GB", format!("{}{}", self.rng.letters(4), self.rng.digits(14)))
                };
                let check = iban_check(country, &rest);
                let full = format!("{country}{check:02}{rest}");
                let s = if self.rng.chance(50) { grouped(&full, 4, " ") } else { full };
                vec![phi(&s, "IBAN_CODE")]
            }
            "claim" => {
                let s = match self.format(3) {
                    0 => format!("CLM-{}", self.rng.digits(10)),
                    1 => format!("CLM{}", self.rng.digits(9)),
                    _ => self.rng.number(11),
                };
                vec![phi(&s, "US_CLAIM_NUMBER")]
            }
            "rx" => {
                let s = match self.format(3) {
                    0 => format!("RX{}", self.rng.digits(7)),
                    1 => format!("RX-{}", self.rng.digits(8)),
                    _ => self.rng.number(8),
                };
                vec![phi(&s, "US_PRESCRIPTION_NUMBER")]
            }
            "pa" => {
                let s = if self.rng.chance(60) { format!("PA{}", self.rng.digits(8)) } else { self.rng.number(9) };
                vec![phi(&s, "US_PRIOR_AUTHORIZATION_NUMBER")]
            }
            "ref" => {
                let s = if self.rng.chance(60) { format!("REF-{}", self.rng.digits(8)) } else { format!("REF{}", self.rng.digits(9)) };
                vec![phi(&s, "US_REFERRAL_NUMBER")]
            }
            "street" | "street2" => {
                let unit = self.rng.chance(10);
                vec![phi(&self.street(unit), "LOCATION")]
            }
            "street_unit" => vec![phi(&self.street(true), "LOCATION")],
            "street_uc" => vec![phi(&upper(&self.street(false)), "LOCATION")],
            "street_plus" => vec![phi(&self.street(false).replace(' ', "+"), "LOCATION")],
            "pobox" => {
                let s = format!("{} {}", self.rng.pick(&["PO Box", "P.O. Box", "POB"]), self.rng.range(10, 9999));
                vec![phi(&s, "LOCATION")]
            }
            "city" => {
                let (c, _, _) = self.cached_city();
                vec![phi(&c, "LOCATION")]
            }
            "city_uc" => {
                let (c, _, _) = self.cached_city();
                vec![phi(&upper(&c), "LOCATION")]
            }
            "city2" => {
                let (c, _, _) = self.city();
                vec![phi(c, "LOCATION")]
            }
            "state_opt" => {
                let (_, s, _) = self.cached_city();
                vec![optional(&s, "LOCATION")]
            }
            "zip" => {
                let (_, _, z) = self.cached_city();
                vec![phi(&z, "US_ZIP_CODE")]
            }
            "zip4" => {
                let (_, _, z) = self.cached_city();
                let s = format!("{z}-{}", self.rng.digits(4));
                vec![phi(&s, "US_ZIP_CODE")]
            }
            "csz" => {
                let (c, s, z) = self.cached_city();
                match self.format(4) {
                    0 => vec![phi(&c, "LOCATION"), plain(", "), optional(&s, "LOCATION"), plain(" "), phi(&z, "US_ZIP_CODE")],
                    1 => vec![phi(&c, "LOCATION"), plain(" "), optional(&s, "LOCATION"), plain(" "), phi(&z, "US_ZIP_CODE")],
                    2 => vec![phi(&c, "LOCATION"), plain(", "), optional(&Self::state_name(&s), "LOCATION"), plain(" "), phi(&z, "US_ZIP_CODE")],
                    _ => {
                        let zip4 = format!("{z}-{}", self.rng.digits(4));
                        vec![phi(&upper(&c), "LOCATION"), plain(" "), optional(&s, "LOCATION"), plain(" "), phi(&zip4, "US_ZIP_CODE")]
                    }
                }
            }
            _ => return None,
        };
        Some(segs)
    }

    fn person_slot(&mut self, p: &Person, form: &str) -> Vec<Seg> {
        let o = p.origin;
        let s = match form {
            "name" => p.full(),
            "first" => p.first.clone(),
            "last" => p.last.clone(),
            "name_lc" => lower(&p.full()),
            "first_lc" => lower(&p.first),
            "last_lc" => lower(&p.last),
            "name_uc" => upper(&p.full()),
            "last_uc" => upper(&p.last),
            "last_first" => format!("{}, {}", p.last, p.first),
            "last_first_uc" => upper(&format!("{}, {}", p.last, p.first)),
            "last_init" => format!("{}, {}.", p.last, initial(&p.first)),
            "init_last" => format!("{}. {}", initial(&p.first), p.last),
            "first_init" => format!("{} {}.", p.first, initial(&p.last)),
            "first_mi_last" => format!("{} {}. {}", p.first, p.middle, p.last),
            "user" => {
                let u = self.username(p);
                return vec![named(&u, o)];
            }
            "user_path" => {
                let u = self.username(p);
                return vec![named(&u, o)];
            }
            "email" | "email_urlenc" => {
                let local = if self.rng.chance(10) { format!("{}+portal", self.username(p)) } else { self.username(p) };
                let domain = self.rng.pick(names::EMAIL_DOMAINS);
                let at = if form == "email" { "@" } else { "%40" };
                return vec![phi(&format!("{local}{at}{domain}"), "EMAIL_ADDRESS")];
            }
            "name_plus" => p.full().replace(' ', "+"),
            "name_pct" => fold_keep_case(&p.first) + "%20" + &fold_keep_case(&p.last),
            _ => p.full(),
        };
        vec![named(&s, o)]
    }

    /// The text of a filler slot: something that isn't PHI.
    fn filler(&mut self, name: &str) -> String {
        let r = &mut *self.rng;
        match name {
            "ts" | "ts2" => {
                let d = Date { y: r.range(2025, 2026) as u32, m: r.range(1, 12) as u32, d: r.range(1, 28) as u32 };
                let (h, mi, s) = (r.below(24), r.below(60), r.below(60));
                match r.below(3) {
                    0 => format!("{}T{h:02}:{mi:02}:{s:02}.{:03}Z", d.format(0), r.below(1000)),
                    1 => format!("{}T{h:02}:{mi:02}:{s:02}Z", d.format(0)),
                    _ => format!("{}T{h:02}:{mi:02}:{s:02}.{}+00:00", d.format(0), r.digits(6)),
                }
            }
            "ts_space" => {
                let d = Date { y: r.range(2025, 2026) as u32, m: r.range(1, 12) as u32, d: r.range(1, 28) as u32 };
                format!("{} {:02}:{:02}:{:02}", d.format(0), r.below(24), r.below(60), r.below(60))
            }
            "syslog_ts" => {
                let d = Date { y: 2026, m: r.range(1, 12) as u32, d: r.range(1, 28) as u32 };
                format!("{} {:>2} {:02}:{:02}:{:02}", d.mon(), d.d, r.below(24), r.below(60), r.below(60))
            }
            "nginx_ts" => {
                let d = Date { y: r.range(2025, 2026) as u32, m: r.range(1, 12) as u32, d: r.range(1, 28) as u32 };
                format!("{:02}/{}/{}:{:02}:{:02}:{:02} +0000", d.d, d.mon(), d.y, r.below(24), r.below(60), r.below(60))
            }
            "rfc1123" => {
                let d = Date { y: r.range(2025, 2026) as u32, m: r.range(1, 12) as u32, d: r.range(1, 28) as u32 };
                format!("{}, {:02} {} {} {:02}:{:02}:{:02} GMT", d.weekday(), d.d, d.mon(), d.y, r.below(24), r.below(60), r.below(60))
            }
            "date_plain" => Date { y: r.range(2025, 2027) as u32, m: r.range(1, 12) as u32, d: r.range(1, 28) as u32 }.format(0),
            "date_long_plain" => Date { y: r.range(2025, 2027) as u32, m: r.range(1, 12) as u32, d: r.range(1, 28) as u32 }.format(4),
            "month_year" => format!("{} {}", MONTHS[r.below(12) as usize], r.range(2024, 2026)),
            "epoch" => format!("17{}", r.digits(8)),
            "epoch_ms" => format!("17{}", r.digits(11)),
            "time" => format!("{:02}:{:02}", r.range(7, 19), r.below(60)),
            "hh" => format!("{:02}", r.below(24)),
            "ss" => format!("{:02}", r.below(60)),
            "mmdd" => format!("{:02}{:02}", r.range(1, 12), r.range(1, 28)),
            "uuid" => format!("{}-{}-4{}-{}{}-{}", r.hex(8), r.hex(4), r.hex(3), r.pick(&["8", "9", "a", "b"]), r.hex(3), r.hex(12)),
            "hex" => r.hex(32),
            "span" => r.hex(16),
            "hex8" => r.hex(8),
            "sha" => r.hex(7),
            "sha256" => r.hex(64),
            "n" => r.range(1, 999).to_string(),
            "n4" => r.range(1000, 9999).to_string(),
            "d" => r.below(10).to_string(),
            "big" => r.range(10_000, 99_999_999).to_string(),
            "ms" => r.range(1, 4999).to_string(),
            "ms3" => format!("{:03}", r.below(1000)),
            "port" => r.pick(&["8080", "8443", "9090", "3000", "5432", "6379", "9092", "4317", "4318", "50051"]).to_string(),
            "pid" => r.range(100, 65000).to_string(),
            "pct" => format!("{}.{}", r.below(100), r.digits(2)),
            "amount" => format!("{}.{}", r.range(5, 2400), r.digits(2)),
            "age" => r.range(19, 88).to_string(),
            "level" => r.pick(&["INFO", "WARN", "ERROR", "DEBUG", "INFO", "INFO"]).to_string(),
            "level_lc" => r.pick(&["info", "warn", "error", "debug", "info"]).to_string(),
            "method" => r.pick(&["GET", "POST", "PUT", "PATCH", "DELETE"]).to_string(),
            "status" => r.pick(&["200", "201", "204", "400", "401", "403", "404", "409", "422", "500", "502", "503"]).to_string(),
            "weekday" => r.pick(&["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]).to_string(),
            "sexw" => r.pick(&["F", "M", "female", "male", "woman", "man"]).to_string(),
            "ver" => match r.below(4) {
                0 => format!("{}.{}.{}", r.below(5), r.below(30), r.below(20)),
                1 => format!("v{}.{}.{}", r.below(5), r.below(30), r.below(20)),
                2 => format!("{}.{}.{}-rc.{}", r.below(5), r.below(30), r.below(20), r.range(1, 5)),
                _ => format!("2025.{}.{}", r.range(1, 12), r.below(30)),
            },
            "pod" => {
                let svc = r.pick(templates::SERVICES).to_string();
                format!("{svc}-{}-{}", r.hex(10), r.hex(5))
            }
            "region" => r.pick(&["us-east-1", "us-west-2", "eu-west-1", "eu-central-1", "ap-southeast-2", "ca-central-1"]).to_string(),
            "tenant" => match r.below(3) {
                0 => format!("tenant-{:04}", r.below(10000)),
                1 => format!("t_{}", r.hex(6)),
                _ => format!("org-{}", r.range(10, 999)),
            },
            other => templates::filler_list(other).map(|l| r.pick(l).to_string()).unwrap_or_else(|| panic!("unknown slot {other}")),
        }
    }

    fn fill(&mut self, template: &str, out: &mut Text) {
        let mut rest = template;
        while let Some(open) = rest.find('‹') {
            out.push(&plain(&rest[..open]));
            let after = &rest[open + '‹'.len_utf8()..];
            let close = after.find('›').unwrap_or_else(|| panic!("unclosed slot in {template}"));
            let slot = &after[..close];
            rest = &after[close + '›'.len_utf8()..];
            if let Some(segs) = self.cache.get(slot) {
                for s in segs.clone() {
                    out.push(&s);
                }
                continue;
            }
            if let Some(segs) = self.phi_slot(slot) {
                for s in &segs {
                    out.push(s);
                }
                self.cache.insert(slot.to_string(), segs);
            } else {
                let text = self.filler(slot);
                // A filler can name other fillers, as a log header does.
                if text.contains('‹') {
                    self.fill(&text, out);
                } else {
                    out.push(&plain(&text));
                }
            }
        }
        out.push(&plain(rest));
    }
}

fn fold_keep_case(s: &str) -> String {
    let folded = fold(s);
    let mut out = String::new();
    for (i, c) in folded.chars().enumerate() {
        if i == 0 {
            out.push(c.to_ascii_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// A text as it is built, with its spans.
pub struct Text {
    pub text: String,
    pub spans: Vec<Span>,
}

impl Text {
    fn push(&mut self, seg: &Seg) {
        let start = self.text.len();
        self.text.push_str(&seg.text);
        if let Some(l) = &seg.label {
            self.spans.push(Span { start, end: self.text.len(), entity: l.entity.to_string(), origin: l.origin.clone(), optional: l.optional });
        }
    }
}

/// Fills one template, for tests and for the generator.
pub fn render(template: &str, seed: u64, split: Split) -> Text {
    let mut rng = Rng::new(seed);
    let mut f = Filler { rng: &mut rng, split, people: BTreeMap::new(), cache: BTreeMap::new(), birth: None };
    let mut t = Text { text: String::new(), spans: Vec::new() };
    f.fill(template, &mut t);
    t
}

/// The templates of a category that a split may use.
pub fn usable(c: &Category, split: Split) -> Vec<&'static str> {
    c.templates.iter().enumerate().filter(|(i, _)| split == Split::Test || i % 4 != 3).map(|(_, t)| *t).collect()
}

/// The whole split: `total` texts, shared out among the categories by their weights.
pub fn generate(split: Split, seed: u64, total: usize) -> Vec<Item> {
    let mut items = Vec::new();
    let weights: u64 = templates::CATEGORIES.iter().map(|c| c.weight).sum();
    for (ci, c) in templates::CATEGORIES.iter().enumerate() {
        let count = (total as u64 * c.weight / weights) as usize;
        let mut rng = Rng::new(mix(seed, ci as u64 + 1));
        let pool = usable(c, split);
        for k in 0..count {
            let template = *rng.pick(&pool);
            let mut f = Filler { rng: &mut rng, split, people: BTreeMap::new(), cache: BTreeMap::new(), birth: None };
            let mut t = Text { text: String::new(), spans: Vec::new() };
            if f.rng.chance(c.header) {
                let h = f.format(templates::HEADERS.len());
                f.fill(templates::HEADERS[h], &mut t);
            }
            f.fill(template, &mut t);
            items.push(Item { id: format!("{}-{}-{:04}", split.name(), c.name, k), category: c.name.to_string(), text: t.text, spans: t.spans });
        }
    }
    items
}

/// One item as a line of JSON.
pub fn to_json(item: &Item) -> String {
    let mut out = String::new();
    out.push_str("{\"id\":");
    json::write_string(&mut out, &item.id);
    out.push_str(",\"category\":");
    json::write_string(&mut out, &item.category);
    out.push_str(",\"text\":");
    json::write_string(&mut out, &item.text);
    out.push_str(",\"spans\":[");
    for (i, s) in item.spans.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!("{{\"start\":{},\"end\":{},\"entity\":", s.start, s.end));
        json::write_string(&mut out, &s.entity);
        if !s.origin.is_empty() {
            out.push_str(",\"origin\":");
            json::write_string(&mut out, &s.origin);
        }
        if s.optional {
            out.push_str(",\"optional\":true");
        }
        out.push('}');
    }
    out.push_str("]}");
    out
}

/// Reads one line of the corpus.
pub fn from_json(line: &str) -> Result<Item, String> {
    let v = json::parse(line).map_err(|e| format!("bad JSON: {e:?}"))?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(|x| x.to_string()).ok_or_else(|| format!("missing {k}"));
    let text = s("text")?;
    let mut spans = Vec::new();
    for sp in v.get("spans").and_then(|x| x.as_array()).ok_or("missing spans")? {
        let start = sp.get("start").and_then(|x| x.as_u64()).ok_or("span without start")? as usize;
        let end = sp.get("end").and_then(|x| x.as_u64()).ok_or("span without end")? as usize;
        if start >= end || end > text.len() || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return Err(format!("span {start}..{end} doesn't fit its text"));
        }
        let entity = sp.get("entity").and_then(|x| x.as_str()).ok_or("span without entity")?.to_string();
        let origin = sp.get("origin").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let optional = sp.get("optional").and_then(|x| x.as_bool()).unwrap_or(false);
        spans.push(Span { start, end, entity, origin, optional });
    }
    Ok(Item { id: s("id")?, category: s("category")?, text, spans })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_labeled_exactly() {
        let t = render("pt ‹name› dob ‹dob_iso›, again ‹name›; ‹uuid›", 7, Split::Test);
        assert_eq!(t.spans.len(), 3);
        assert_eq!(t.spans[0].entity, "PERSON");
        assert_eq!(t.spans[1].entity, "DATE_TIME");
        assert_eq!(&t.text[t.spans[0].start..t.spans[0].end], &t.text[t.spans[2].start..t.spans[2].end]);
        assert!(t.text.starts_with("pt "));
    }

    #[test]
    fn a_midnight_time_is_optional() {
        let segs = date_segs(Date { y: 1984, m: 3, d: 7 }, 14);
        let mut t = Text { text: String::new(), spans: Vec::new() };
        for s in &segs {
            t.push(s);
        }
        assert_eq!(t.text, "1984-03-07 00:00:00");
        assert_eq!((t.spans[0].start, t.spans[0].end, t.spans[0].optional), (0, 10, false));
        assert_eq!((t.spans[1].start, t.spans[1].end, t.spans[1].optional), (11, 19, true));
    }

    #[test]
    fn cards_pass_luhn_and_ibans_mod_97() {
        assert_eq!(luhn_digit("7992739871"), 3);
        // The textbook IBAN: GB82 WEST 1234 5698 7654 32.
        assert_eq!(iban_check("GB", "WEST12345698765432"), 82);
    }

    #[test]
    fn names_fold_to_ascii() {
        assert_eq!(fold("Łukasz"), "lukasz");
        assert_eq!(fold("O'Donnell"), "odonnell");
        assert_eq!(fold("de la Cruz"), "delacruz");
        assert_eq!(fold("Núñez"), "nunez");
    }

    #[test]
    fn the_corpus_is_a_function_of_its_seed() {
        let a = generate(Split::Dev, 11, 120);
        let b = generate(Split::Dev, 11, 120);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b.iter()) {
            assert_eq!(to_json(x), to_json(y));
            let back = from_json(&to_json(x)).unwrap();
            assert_eq!(back.spans, x.spans);
            assert_eq!(back.text, x.text);
        }
    }

    #[test]
    fn negatives_have_no_labels() {
        for item in generate(Split::Test, 5, 400) {
            if item.category.starts_with("neg_") {
                assert!(item.spans.is_empty(), "{} has labels", item.id);
            } else {
                assert!(item.spans.iter().any(|s| !s.optional), "{} has none", item.id);
            }
        }
    }
}
