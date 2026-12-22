mod languages;
mod names;
mod small_talk;
mod templates;

#[cfg(test)]
mod tests;

use languages::LANGUAGE_FAMILIES;
use names::{LatinOrigin, NativeScript, CITIES, COUNTRIES, LATIN_ORIGINS, NATIVE_SCRIPTS, ORGANIZATIONS};
use random::SplitMix64;
use std::collections::HashSet;
use small_talk::SMALL_TALK_FAMILY;
use templates::*;

pub const PERSON: &str = "PERSON";
pub const DATE_TIME: &str = "DATE_TIME";
pub const LOCATION: &str = "LOCATION";
pub const ORGANIZATION: &str = "ORGANIZATION";
pub const PHONE_NUMBER: &str = "PHONE_NUMBER";
pub const RECORD_NUMBER: &str = "MEDICAL_RECORD_NUMBER";

const JOINED_PERCENT_OF_EXAMPLES: u64 = 8;
const MOST_JOINED_PARTS: u64 = 14;
const FIRST_STAGE_MAKERS: usize = 4;
const EVALUATION_SEED: u64 = 1;
const EVALUATION_TEXTS: usize = 3000;
const SHORTEST_VOCABULARY_WORD: usize = 3;

const LOWERCASED_PERCENT_OF_EXAMPLES: u64 = 9;
const UPPERCASED_PERCENT_OF_EXAMPLES: u64 = 9;
const NATIVE_PERCENT_OF_PEOPLE: u64 = 20;
const MONTH_NAMES: &[&str] = &["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const HONORIFICS: &[&str] = &["Dr. ", "Dr ", "Mrs. ", "Mr. ", "Ms. ", "Prof. ", "Nurse "];

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub entity: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Names,
    Styles,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Example {
    pub id: String,
    pub family: usize,
    pub text: String,
    pub spans: Vec<Span>,
}

struct Person {
    given: String,
    family: String,
    family_name_first: bool,
    separator: &'static str,
    is_latin: bool,
}

type NativeNames = (&'static NativeScript, Vec<&'static str>, Vec<&'static str>);

struct Pools {
    latin: Vec<(Vec<&'static str>, Vec<&'static str>, u64)>,
    native: Vec<NativeNames>,
    cities: Vec<&'static str>,
    streets: Vec<&'static str>,
    street_kinds: Vec<&'static str>,
    countries: Vec<&'static str>,
    excluded: HashSet<String>,
}

pub fn excluded_words() -> HashSet<String> {
    let mut words = HashSet::new();
    let mut add = |name: &str| {
        words.extend(name_words(name));
        let characters: Vec<char> = name.chars().collect();
        if !name.contains(' ') && characters.first().is_some_and(|first| is_unspaced_script(*first)) && characters.len() > 1 {
            words.insert(characters[0].to_string());
            words.insert(characters[1..].iter().collect::<String>());
        }
    };
    for origin in evaluation::names::ORIGINS.iter().chain(evaluation::names::HELD_OUT_ORIGINS) {
        origin.first.iter().chain(origin.last.iter()).for_each(|name| add(name));
    }
    for (name, _) in evaluation::names::NATIVE_SCRIPT_NAMES.iter().chain(evaluation::names::HELD_OUT_NATIVE_SCRIPT_NAMES) {
        add(name);
    }
    for (city, _, _) in evaluation::names::CITIES {
        add(city);
    }
    for (state, _) in evaluation::names::STATE_NAMES {
        add(state);
    }
    synth::FIRST_NAMES.iter().chain(synth::LAST_NAMES.iter()).for_each(|name| add(name));
    words
}

fn is_unspaced_script(character: char) -> bool {
    matches!(character as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF)
}

pub fn name_words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    for word in name.split(|character: char| character.is_whitespace() || matches!(character, ',' | '.' | '+' | '_' | '-' | '%')).filter(|word| !word.is_empty()) {
        let lowered = word.to_lowercase();
        let folded = ascii_fold(word);
        if !folded.is_empty() && folded != lowered {
            words.push(folded);
        }
        words.push(lowered);
    }
    words
}

fn is_clean(name: &str, excluded: &HashSet<String>) -> bool {
    name_words(name).iter().all(|word| !excluded.contains(word))
}

impl Pools {
    fn new(stage: Stage) -> Pools {
        let excluded = excluded_words();
        let clean = |names: &[&'static str]| names.iter().copied().filter(|name| is_clean(name, &excluded)).collect::<Vec<_>>();
        let latin = LATIN_ORIGINS
            .iter()
            .flat_map(|origin: &LatinOrigin| std::iter::repeat((clean(origin.given), clean(origin.family), origin.family_name_first_percent)).take(origin.weight))
            .collect();
        let native = NATIVE_SCRIPTS.iter().map(|script| (script, clean(script.given), clean(script.family))).collect();
        let (cities, countries) = (clean(CITIES), clean(COUNTRIES));
        let (streets, street_kinds) = match stage {
            Stage::Names => (STREET_NAMES.to_vec(), STREET_KINDS.to_vec()),
            Stage::Styles => (clean(&[STREET_NAMES, MORE_STREET_NAMES].concat()), [STREET_KINDS, MORE_STREET_KINDS].concat()),
        };
        Pools { latin, native, cities, streets, street_kinds, countries, excluded }
    }

    fn latin_person(&self, random: &mut SplitMix64) -> Person {
        let (given, family, family_name_first_percent) = random.pick(&self.latin);
        Person {
            given: random.pick(given).to_string(),
            family: random.pick(family).to_string(),
            family_name_first: random.percent_chance(*family_name_first_percent),
            separator: " ",
            is_latin: true,
        }
    }

    fn person_of_script(&self, script_name: &str, random: &mut SplitMix64) -> Person {
        let of_script = self.native.iter().find(|(script, _, _)| script.name == script_name).expect("a script with names");
        Pools::person_from(of_script, random)
    }

    fn native_person(&self, random: &mut SplitMix64) -> Person {
        Pools::person_from(random.pick(&self.native), random)
    }

    fn person_from((script, given, family): &NativeNames, random: &mut SplitMix64) -> Person {
        Person {
            given: random.pick(given).to_string(),
            family: random.pick(family).to_string(),
            family_name_first: script.family_name_first,
            separator: script.separator,
            is_latin: false,
        }
    }
}

impl Person {
    fn full(&self) -> String {
        if self.family_name_first {
            format!("{}{}{}", self.family, self.separator, self.given)
        } else {
            format!("{}{}{}", self.given, self.separator, self.family)
        }
    }

    fn styled(&self, random: &mut SplitMix64) -> String {
        if !self.is_latin {
            return self.full();
        }
        let initial = self.given.chars().next().map(String::from).unwrap_or_default();
        match random.below(100) {
            0..=54 => self.full(),
            55..=64 => format!("{}, {}", self.family, self.given),
            65..=71 => self.full().to_uppercase(),
            72..=77 => format!("{initial}. {}", self.family),
            78..=83 => format!("{} {}. {}", self.given, random.uppercase_letters(1), self.family),
            84..=89 => self.full().to_lowercase(),
            90..=94 => format!("{} {}", self.given, self.family.to_uppercase()),
            _ => format!("{}-{} {}", self.given, random.pick(&["Marie", "Jean", "Louise", "Claire", "Pierre"]), self.family),
        }
    }

    fn handle(&self, random: &mut SplitMix64) -> String {
        let given = ascii_fold(&self.given);
        let family = ascii_fold(&self.family);
        let initial = given.chars().next().map(String::from).unwrap_or_default();
        match random.below(9) {
            0 => format!("{given}.{family}"),
            7 => format!("{given}-{family}"),
            8 => format!("{given}{}", &family[..family.len().min(1)]),
            1 => format!("{initial}{family}"),
            2 => format!("{given}{}", &family[..family.len().min(1)]),
            3 => format!("{given}_{family}"),
            4 => format!("{family}.{given}"),
            5 => format!("{given}{family}{}", random.between(1, 99)),
            _ => format!("{initial}{family}{}", random.between(1, 9)),
        }
    }
}

fn ascii_fold(name: &str) -> String {
    let mut folded = String::new();
    for character in name.chars().flat_map(char::to_lowercase) {
        let plain = match character {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ą' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'ě' | 'ę' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'ı' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ő' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'ů' => 'u',
            'ñ' | 'ń' => 'n',
            'ç' | 'č' | 'ć' => 'c',
            'ł' => 'l',
            'ś' | 'š' | 'ş' => 's',
            'ź' | 'ż' | 'ž' => 'z',
            'ğ' => 'g',
            'ř' => 'r',
            'ý' => 'y',
            'đ' => 'd',
            letter if letter.is_ascii_lowercase() => letter,
            _ => continue,
        };
        folded.push(plain);
    }
    folded
}

struct Builder<'a> {
    pools: &'a Pools,
    random: &'a mut SplitMix64,
    text: String,
    spans: Vec<Span>,
    unused_name_parts: Option<(String, String)>,
}

impl Builder<'_> {
    fn push(&mut self, value: &str, entity: Option<&'static str>) {
        let start = self.text.len();
        self.text.push_str(value);
        if let Some(entity) = entity {
            if !value.is_empty() {
                self.spans.push(Span { start, end: self.text.len(), entity });
            }
        }
    }

    fn fill(&mut self, template: &str) {
        let mut rest = template;
        while let Some(open) = rest.find(SLOT_OPEN) {
            self.push(&rest[..open], None);
            let after = &rest[open + SLOT_OPEN.len_utf8()..];
            let close = after.find(SLOT_CLOSE).unwrap_or(after.len());
            self.slot(&after[..close]);
            rest = after.get(close + SLOT_CLOSE.len_utf8()..).unwrap_or("");
        }
        self.push(rest, None);
    }

    fn person(&mut self) -> Person {
        if self.random.percent_chance(NATIVE_PERCENT_OF_PEOPLE) {
            self.pools.native_person(self.random)
        } else {
            self.pools.latin_person(self.random)
        }
    }

    fn name_part(&mut self, given: bool) -> String {
        let (given_part, family_part) = match self.unused_name_parts.take() {
            Some(parts) => parts,
            None => {
                let person = self.person();
                self.unused_name_parts = Some((person.given.clone(), person.family.clone()));
                (person.given, person.family)
            }
        };
        if given { given_part } else { family_part }
    }

    fn slot(&mut self, slot: &str) {
        let (value, entity): (String, Option<&'static str>) = match slot {
            "person" => {
                let person = self.person();
                (person.styled(self.random), Some(PERSON))
            }
            "person_lower" => (self.pools.latin_person(self.random).full().to_lowercase(), Some(PERSON)),
            "PERSON_UPPER" => (self.pools.latin_person(self.random).full().to_uppercase(), Some(PERSON)),
            "person_url" => {
                let person = self.pools.latin_person(self.random);
                let joiner = *self.random.pick(&["+", "%20"]);
                (format!("{}{joiner}{}", person.given, person.family), Some(PERSON))
            }
            "given" => (self.name_part(true), Some(PERSON)),
            "family" => (self.name_part(false), Some(PERSON)),
            "given_lower" => (self.pools.latin_person(self.random).given.to_lowercase(), Some(PERSON)),
            "given_initial" => (self.pools.latin_person(self.random).given.chars().next().map(String::from).unwrap_or_default(), Some(PERSON)),
            "native" => {
                let person = self.pools.native_person(self.random);
                let value = if self.random.percent_chance(15) { person.given } else { person.full() };
                (value, Some(PERSON))
            }
            "chinese_person" => (self.pools.person_of_script("chinese", self.random).full(), Some(PERSON)),
            "chinese_family" => (self.pools.person_of_script("chinese", self.random).family, Some(PERSON)),
            "japanese_person" => (self.pools.person_of_script("japanese", self.random).full(), Some(PERSON)),
            "japanese_family" => (self.pools.person_of_script("japanese", self.random).family, Some(PERSON)),
            "korean_person" => (self.pools.person_of_script("korean", self.random).full(), Some(PERSON)),
            "handle" => loop {
                let handle = self.pools.latin_person(self.random).handle(self.random);
                if is_clean(&handle, &self.pools.excluded) {
                    break (handle, Some(PERSON));
                }
            },
            "honorific_family" => {
                let honorific = *self.random.pick(HONORIFICS);
                let family = self.person().family;
                self.push(honorific, None);
                (family, Some(PERSON))
            }
            "birth_date" => (personal_date(self.random, 1930, 2015), Some(DATE_TIME)),
            "care_date" => (personal_date(self.random, 2019, 2031), Some(DATE_TIME)),
            "city" => {
                let place = if self.random.percent_chance(85) { self.random.pick(&self.pools.cities).to_string() } else { self.random.pick(&self.pools.countries).to_string() };
                (place, Some(LOCATION))
            }
            "organization" => (self.random.pick(ORGANIZATIONS).to_string(), Some(ORGANIZATION)),
            "record" => (record_number(self.random), Some(RECORD_NUMBER)),
            "compact_date" => {
                let (year, month, day) = (self.random.between(2019, 2031), self.random.between(1, 12), self.random.between(1, 28));
                (format!("{year}{month:02}{day:02}"), Some(DATE_TIME))
            }
            "CITY_UPPER" => (self.random.pick(&self.pools.cities).to_uppercase(), Some(LOCATION)),
            "FAMILY_UPPER" => (self.name_part(false).to_uppercase(), Some(PERSON)),
            "street" => (street(self.pools, self.random), Some(LOCATION)),
            "STREET_UPPER" => (street(self.pools, self.random).to_uppercase(), Some(LOCATION)),
            "zip" => (self.random.digits(5), Some(LOCATION)),
            "any_phone" => (any_phone(self.random), Some(PHONE_NUMBER)),
            "phone" => (format!("+1-{}-555-01{}", self.random.between(201, 989), self.random.digits(2)), Some(PHONE_NUMBER)),
            other => (noise(other, self.random), None),
        };
        self.push(&value, entity);
    }
}

fn record_number(random: &mut SplitMix64) -> String {
    match random.below(8) {
        0 => random.digits(6),
        1 => format!("{}{}", random.between(1, 9), random.digits(7)),
        2 => format!("{}{}", random.between(1, 9), random.digits(8)),
        3 => format!("{}-{}", random.digits(4), random.digits(4)),
        4 => format!("{}{}-{}", random.uppercase_letters(1), random.digits(2), random.digits(5)),
        5 => format!("{}{}", random.uppercase_letters(1), random.digits(7)),
        6 => format!("{}{}", random.uppercase_letters(2), random.digits(6)),
        _ => format!("{}-{}", random.uppercase_letters(2), random.digits(8)),
    }
}

fn street(pools: &Pools, random: &mut SplitMix64) -> String {
    let direction = if random.percent_chance(25) { format!("{} ", random.pick(&["N", "S", "E", "W", "SE", "North"])) } else { String::new() };
    let unit = match random.below(5) {
        0 => format!(" Apt {}", random.between(1, 40)),
        1 => format!(", Unit {}", random.uppercase_letters(1)),
        _ => String::new(),
    };
    format!("{} {direction}{} {}{unit}", random.between(2, 19999), random.pick(&pools.streets), random.pick(&pools.street_kinds))
}

fn any_phone(random: &mut SplitMix64) -> String {
    let (area, line) = (random.between(201, 989), random.digits(2));
    match random.below(8) {
        0 => format!("({area}) 555-01{line}"),
        1 => format!("({area})555-01{line}"),
        2 => format!("{area}-555-01{line}"),
        3 => format!("{area}.555.01{line}"),
        4 => format!("{area} 555 01{line}"),
        5 => format!("{area}55501{line}"),
        6 => format!("+44 20 7946 09{line}"),
        _ => format!("+1-{area}-555-01{line}"),
    }
}

fn personal_date(random: &mut SplitMix64, first_year: u64, last_year: u64) -> String {
    let (year, month, day) = (random.between(first_year, last_year), random.between(1, 12), random.between(1, 28));
    let month_name = MONTH_NAMES[month as usize - 1];
    match random.below(10) {
        0 | 7 => format!("{year}-{month:02}-{day:02}"),
        1 => format!("{month:02}/{day:02}/{year}"),
        2 => format!("{day:02}.{month:02}.{year}"),
        3 => format!("{day} {} {year}", &month_name[..3]),
        4 => format!("{month_name} {day}, {year}"),
        5 => format!("{year}{month:02}{day:02}"),
        8 => format!("{} {day:02}, {year}", &month_name[..3]),
        9 => format!("{day} {} {year}", month_name[..3].to_uppercase()),
        _ => format!("{month}/{day}/{}", year % 100),
    }
}

fn event_time(random: &mut SplitMix64) -> String {
    let (year, month, day) = (random.between(2024, 2031), random.between(1, 12), random.between(1, 28));
    let (hour, minute, second) = (random.below(24), random.below(60), random.below(60));
    match random.below(3) {
        0 => format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{}Z", random.digits(3)),
        1 => format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02},{}", random.digits(3)),
        _ => format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}+00:00"),
    }
}

fn noise(slot: &str, random: &mut SplitMix64) -> String {
    let pick = |random: &mut SplitMix64, items: &[&str]| random.pick(items).to_string();
    match slot {
        "event_time" => event_time(random),
        "event_date" => format!("{}-{:02}-{:02}", random.between(2024, 2031), random.between(1, 12), random.between(1, 28)),
        "event_clock" => format!("{:02}:{:02}:{:02}", random.below(24), random.below(60), random.below(60)),
        "clock" => format!("{}:{:02} {}", random.between(1, 12), random.below(4) * 15, pick(random, &["AM", "PM"])),
        "epoch_seconds" => format!("17{}", random.digits(8)),
        "milliseconds" => random.digits(3),
        "level" => pick(random, LEVELS),
        "priority" => random.between(8, 191).to_string(),
        "pid" => random.between(100, 65000).to_string(),
        "service" => pick(random, SERVICES),
        "host" => pick(random, HOSTS),
        "region" => pick(random, REGIONS),
        "infrastructure_name" => pick(random, INFRASTRUCTURE_NAMES),
        "library" => pick(random, LIBRARIES),
        "module" => pick(random, MODULES),
        "function" => pick(random, FUNCTIONS),
        "package" => pick(random, PACKAGES),
        "class" => pick(random, CLASSES),
        "method" => pick(random, METHODS),
        "exception" => pick(random, EXCEPTIONS),
        "bait" => pick(random, BAIT),
        "font" => pick(random, FONTS),
        "algorithm" => pick(random, ALGORITHMS),
        "brand" => pick(random, BRANDS),
        "product_word" => pick(random, PRODUCT_WORDS),
        "table" => pick(random, TABLES),
        "queue" => pick(random, QUEUES),
        "job" => pick(random, JOBS),
        "flag_name" => pick(random, FLAG_NAMES),
        "panel" => pick(random, PANELS),
        "flag" => pick(random, FLAGS),
        "language" => pick(random, LANGUAGES),
        "reason" => pick(random, REASONS),
        "plan" => pick(random, PLANS),
        "status_word" => pick(random, STATUS_WORDS),
        "scope" => pick(random, SCOPES),
        "priority_word" => pick(random, PRIORITY_WORDS),
        "template_name" => pick(random, TEMPLATE_NAMES),
        "relationship" => pick(random, RELATIONSHIPS),
        "gender" => pick(random, GENDERS),
        "field" => pick(random, FIELDS),
        "asset" => pick(random, ASSETS),
        "bucket" => pick(random, BUCKETS),
        "auth_method" => pick(random, AUTH_METHODS),
        "role" => pick(random, ROLES),
        "command" => pick(random, COMMANDS),
        "door" => pick(random, DOORS),
        "complaint" => pick(random, COMPLAINTS),
        "symptom" => pick(random, SYMPTOMS),
        "medication" => pick(random, MEDICATIONS),
        "condition" => pick(random, CONDITIONS),
        "code" => pick(random, CODES),
        "http_method" => pick(random, HTTP_METHODS),
        "http_status" => pick(random, HTTP_STATUSES),
        "version" => format!("{}.{}.{}", random.below(5), random.below(30), random.below(20)),
        "number" => random.between(10, 99999).to_string(),
        "small" => random.between(1, 9).to_string(),
        "minutes" => random.between(2, 59).to_string(),
        "digits1" => random.digits(1),
        "digits2" => random.digits(2),
        "amount" => format!("{}.{}", random.between(1, 4000), random.digits(2)),
        "hex8" => random.hex_digits(8),
        "tool_name" => pick(random, TOOL_NAMES),
        "specialty" => pick(random, SPECIALTIES),
        "short_condition" => pick(random, SHORT_CONDITIONS),
        "month_name" => pick(random, MONTH_NAMES),
        "month_short" => pick(random, MONTH_NAMES)[..3].to_string(),
        "event_year" => random.between(2022, 2031).to_string(),
        "event_month" => format!("{}-{:02}", random.between(2022, 2031), random.between(1, 12)),
        "big_number" => random.between(1_000_000, 99_999_999).to_string(),
        "digits_five" => random.between(10000, 99999).to_string(),
        "age" => random.between(18, 95).to_string(),
        "sex" => pick(random, &["M", "F", "man", "woman", "male", "female"]),
        "systolic" => random.between(95, 185).to_string(),
        "diastolic" => random.between(55, 110).to_string(),
        "uuid" => format!("{}-{}-4{}-a{}-{}", random.hex_digits(8), random.hex_digits(4), random.hex_digits(3), random.hex_digits(3), random.hex_digits(12)),
        "state_code" => pick(random, STATE_CODES),
        "thread" => format!("T-{}", random.hex_digits(6)),
        "desk" => random.uppercase_letters(1),
        "ip" => format!("10.{}.{}.{}", random.below(256), random.below(256), random.between(1, 254)),
        "domain" => pick(random, RESERVED_DOMAINS),
        "dose" => pick(random, DOSES),
        "frequency" => pick(random, FREQUENCIES),
        "allergen" => pick(random, ALLERGENS),
        "constant" => pick(random, STATES),
        "class_name" => identifier_words(random).concat(),
        "method_name" => format!("{}{}", pick(random, METHOD_VERBS), identifier_words(random).concat()),
        "lower_camel_name" => {
            let words = identifier_words(random);
            format!("{}{}", words[0].to_lowercase(), words[1..].concat())
        }
        "snake_name" => identifier_words(random).iter().map(|word| word.to_lowercase()).collect::<Vec<_>>().join("_"),
        "kebab_name" => identifier_words(random).iter().map(|word| word.to_lowercase()).collect::<Vec<_>>().join("-"),
        "column" => format!("{}_{}", pick(random, IDENTIFIER_WORDS).to_lowercase(), pick(random, &["id", "at", "status", "count", "code", "kind"])),
        unknown => unknown.to_string(),
    }
}

fn identifier_words(random: &mut SplitMix64) -> Vec<&'static str> {
    let count = random.between(1, 3) as usize;
    (0..count).map(|_| *random.pick(IDENTIFIER_WORDS)).collect()
}

fn recased(example: Example, change: fn(&str) -> String) -> Example {
    let mut text = String::with_capacity(example.text.len());
    let mut spans = Vec::with_capacity(example.spans.len());
    let mut kept_to = 0;
    for span in &example.spans {
        text.push_str(&change(&example.text[kept_to..span.start]));
        let start = text.len();
        text.push_str(&change(&example.text[span.start..span.end]));
        spans.push(Span { start, end: text.len(), entity: span.entity });
        kept_to = span.end;
    }
    text.push_str(&change(&example.text[kept_to..]));
    Example { text, spans, ..example }
}

fn sometimes_recased(example: Example, random: &mut SplitMix64) -> Example {
    let roll = random.below(100);
    if roll < LOWERCASED_PERCENT_OF_EXAMPLES {
        recased(example, |text| text.to_lowercase())
    } else if roll < LOWERCASED_PERCENT_OF_EXAMPLES + UPPERCASED_PERCENT_OF_EXAMPLES {
        recased(example, |text| text.to_uppercase())
    } else {
        example
    }
}

struct WeightedFamily {
    weight: u64,
    family: &'static Family,
}

fn families_of(stage: Stage) -> Vec<WeightedFamily> {
    let as_listed = |family: &'static Family| WeightedFamily { weight: family.weight, family };
    let mut families: Vec<WeightedFamily> = FAMILIES.iter().map(as_listed).collect();
    if stage == Stage::Styles {
        families.iter_mut().filter(|weighted| weighted.family.templates == LONE_NAMES).for_each(|weighted| weighted.weight = LONE_NAMES_WEIGHT_WITH_STYLES);
        families.extend(LANGUAGE_FAMILIES.iter().map(as_listed));
        families.push(as_listed(&SMALL_TALK_FAMILY));
    }
    families
}

fn pick_family(families: &[WeightedFamily], random: &mut SplitMix64) -> usize {
    let total: u64 = families.iter().map(|family| family.weight).sum();
    let mut roll = random.below(total);
    for (index, family) in families.iter().enumerate() {
        if roll < family.weight {
            return index;
        }
        roll -= family.weight;
    }
    families.len() - 1
}

pub fn generate(stage: Stage, seed: u64, count: usize, id_prefix: &str) -> Vec<Example> {
    let pools = Pools::new(stage);
    let families = families_of(stage);
    let mut random = SplitMix64::new(seed);
    let mut examples = Vec::with_capacity(count);
    for index in 0..count {
        let parts = if random.percent_chance(JOINED_PERCENT_OF_EXAMPLES) { random.between(2, MOST_JOINED_PARTS) } else { 1 };
        let separator = *random.pick(&["\n", "\n\n", " "]);
        let mut builder = Builder { pools: &pools, random: &mut random, text: String::new(), spans: Vec::new(), unused_name_parts: None };
        let mut first_family = None;
        for part in 0..parts {
            let family_index = pick_family(&families, builder.random);
            let family = families[family_index].family;
            if part > 0 {
                builder.push(separator, None);
            }
            builder.unused_name_parts = None;
            if builder.random.percent_chance(family.header_percent) {
                let header = *builder.random.pick(HEADERS);
                builder.fill(header);
            }
            let template = *builder.random.pick(family.templates);
            builder.fill(template);
            first_family.get_or_insert(family_index);
        }
        let example = Example { id: format!("{id_prefix}-{index:06}"), family: first_family.unwrap_or(0), text: builder.text, spans: builder.spans };
        examples.push(if stage == Stage::Styles { sometimes_recased(example, &mut random) } else { example });
    }
    examples
}

pub fn evaluation_words(stage: Stage) -> HashSet<String> {
    use evaluation::corpus::{generate, generate_attributes, generate_prompts, generate_languages, generate_replies, generate_tool_definitions, Split};
    let mut words = HashSet::new();
    for split in [Split::Dev, Split::Test, Split::HeldOut] {
        let makers = [generate, generate_prompts, generate_attributes, generate_tool_definitions, generate_languages, generate_replies];
        let count = if stage == Stage::Styles { makers.len() } else { FIRST_STAGE_MAKERS };
        for make in &makers[..count] {
            for item in make(split, EVALUATION_SEED, EVALUATION_TEXTS) {
                words.extend(item.text.to_lowercase().split(|character: char| !character.is_alphanumeric()).map(String::from));
            }
        }
    }
    words
}

fn capitalized(word: &str) -> String {
    format!("{}{}", word[..1].to_uppercase(), &word[1..])
}

pub fn generate_from_vocabulary(stage: Stage, vocabulary: &str, seed: u64, count: usize, id_prefix: &str) -> Vec<Example> {
    let mut withheld = evaluation_words(stage);
    withheld.extend(LATIN_ORIGINS.iter().flat_map(|origin| origin.given.iter().chain(origin.family)).flat_map(|name| name_words(name)));
    let words: Vec<&str> = vocabulary
        .lines()
        .filter(|word| word.len() >= SHORTEST_VOCABULARY_WORD && word.bytes().all(|byte| byte.is_ascii_lowercase()) && !withheld.contains(*word))
        .collect();
    let mut random = SplitMix64::new(seed);
    (0..count)
        .map(|index| {
            let mut text = String::new();
            let mut rest = *random.pick(VOCABULARY_TEXT);
            while let Some(open) = rest.find(SLOT_OPEN) {
                text.push_str(&rest[..open]);
                let after = &rest[open + SLOT_OPEN.len_utf8()..];
                let close = after.find(SLOT_CLOSE).unwrap_or(after.len());
                let value = match &after[..close] {
                    "word" => random.pick(&words).to_string(),
                    "Word" => capitalized(random.pick(&words)),
                    "WORD" => random.pick(&words).to_uppercase(),
                    slot => noise(slot, &mut random),
                };
                text.push_str(&value);
                rest = after.get(close + SLOT_CLOSE.len_utf8()..).unwrap_or("");
            }
            text.push_str(rest);
            Example { id: format!("{id_prefix}-{index:06}"), family: families_of(stage).len(), text, spans: Vec::new() }
        })
        .collect()
}

pub fn to_json_line(example: &Example) -> String {
    let mut line = String::from("{\"id\":");
    json::write_string(&mut line, &example.id);
    line.push_str(",\"text\":");
    json::write_string(&mut line, &example.text);
    line.push_str(",\"spans\":[");
    for (index, span) in example.spans.iter().enumerate() {
        if index > 0 {
            line.push(',');
        }
        line.push_str(&format!("{{\"start\":{},\"end\":{},\"entity\":\"{}\"}}", span.start, span.end, span.entity));
    }
    line.push_str("]}");
    line
}

pub fn template_texts() -> Vec<&'static str> {
    families_of(Stage::Styles).iter().flat_map(|weighted| weighted.family.templates.iter().copied()).chain(HEADERS.iter().copied()).chain(VOCABULARY_TEXT.iter().copied()).collect()
}

pub fn decoy_terms() -> Vec<&'static str> {
    BAIT.iter().chain(FONTS).chain(ALGORITHMS).chain(BRANDS).chain(INFRASTRUCTURE_NAMES).copied().collect()
}
