mod forms;
mod languages;
mod names;
mod people;
mod shared_secrets;
mod small_talk;
mod templates;
mod values;

#[cfg(test)]
mod tests;

use evaluation::chat_secrets::capitalized;
use forms::FORM_FAMILIES;
use languages::LANGUAGE_FAMILIES;
use names::{LATIN_ORIGINS, ORGANIZATIONS};
use people::{initial_of, is_clean, name_words, Pools};
use random::SplitMix64;
use shared_secrets::SECRET_FAMILIES;
use small_talk::SMALL_TALK_FAMILY;
use std::collections::HashSet;
use std::fmt::Write;
use templates::*;
use values::{any_phone, compact_date, noise, personal_date, record_number, street};

const PERSON: &str = "PERSON";
const DATE_TIME: &str = "DATE_TIME";
const LOCATION: &str = "LOCATION";
const ORGANIZATION: &str = "ORGANIZATION";
const PHONE_NUMBER: &str = "PHONE_NUMBER";
const RECORD_NUMBER: &str = "MEDICAL_RECORD_NUMBER";
const SECRET: &str = "SECRET";

const JOINED_PERCENT_OF_EXAMPLES: u64 = 8;
const MOST_JOINED_PARTS: u64 = 14;
const FIRST_STAGE_MAKERS: usize = 4;
const EVALUATION_SEED: u64 = 1;
const EVALUATION_TEXTS: usize = 3000;
const SHORTEST_VOCABULARY_WORD: usize = 3;

const LOWERCASED_PERCENT_OF_EXAMPLES: u64 = 9;
const UPPERCASED_PERCENT_OF_EXAMPLES: u64 = 9;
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
    Forms,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Example {
    pub id: String,
    pub family: usize,
    pub text: String,
    pub spans: Vec<Span>,
}

struct Builder<'generator> {
    pools: &'generator Pools,
    random: &'generator mut SplitMix64,
    text: String,
    spans: Vec<Span>,
    unused_name_parts: Option<(String, String)>,
}

fn split_at_slot(template: &str) -> Option<(&str, &str, &str)> {
    let (before, rest) = template.split_once(SLOT_OPEN)?;
    let (slot, after) = rest.split_once(SLOT_CLOSE).unwrap_or((rest, ""));
    Some((before, slot, after))
}

enum Piece<'template> {
    Literal(&'template str),
    Slot(&'template str),
}

fn for_each_piece<'template>(template: &'template str, mut visit: impl FnMut(Piece<'template>)) {
    let mut rest = template;
    while let Some((before, slot, after)) = split_at_slot(rest) {
        visit(Piece::Literal(before));
        visit(Piece::Slot(slot));
        rest = after;
    }
    visit(Piece::Literal(rest));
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
        for_each_piece(template, |piece| match piece {
            Piece::Literal(literal) => self.push(literal, None),
            Piece::Slot(slot) => self.slot(slot),
        });
    }

    fn name_part(&mut self, given: bool) -> String {
        let (given_part, family_part) = match self.unused_name_parts.take() {
            Some(parts) => parts,
            None => {
                let person = self.pools.person(self.random);
                self.unused_name_parts = Some((person.given.clone(), person.family.clone()));
                (person.given, person.family)
            }
        };
        if given { given_part } else { family_part }
    }

    fn slot(&mut self, slot: &str) {
        let (value, entity): (String, Option<&'static str>) = match slot {
            "person" => {
                let person = self.pools.person(self.random);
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
            "given_initial" => (initial_of(&self.pools.latin_person(self.random).given), Some(PERSON)),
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
                let family = self.pools.person(self.random).family;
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
            "compact_date" => (compact_date(self.random), Some(DATE_TIME)),
            "CITY_UPPER" => (self.random.pick(&self.pools.cities).to_uppercase(), Some(LOCATION)),
            "FAMILY_UPPER" => (self.name_part(false).to_uppercase(), Some(PERSON)),
            "street" => (street(self.pools, self.random), Some(LOCATION)),
            "STREET_UPPER" => (street(self.pools, self.random).to_uppercase(), Some(LOCATION)),
            "zip" => (self.random.digits(5), Some(LOCATION)),
            "any_phone" => (any_phone(self.random), Some(PHONE_NUMBER)),
            "phone" => (format!("+1-{}-555-01{}", self.random.between(201, 989), self.random.digits(2)), Some(PHONE_NUMBER)),
            other => match shared_secrets::secret(other, self.random) {
                Some(secret) => (secret, Some(SECRET)),
                None => (shared_secrets::harmless(other, self.random).unwrap_or_else(|| noise(other, self.random)), None),
            },
        };
        self.push(&value, entity);
    }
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
    if stage != Stage::Names {
        families.iter_mut().filter(|weighted| weighted.family.templates == LONE_NAMES).for_each(|weighted| weighted.weight = LONE_NAMES_WEIGHT_WITH_STYLES);
        families.extend(LANGUAGE_FAMILIES.iter().map(as_listed));
        families.push(as_listed(&SMALL_TALK_FAMILY));
        families.extend(SECRET_FAMILIES.iter().map(as_listed));
    }
    if stage == Stage::Forms {
        families.extend(FORM_FAMILIES.iter().map(as_listed));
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
        examples.push(if stage == Stage::Names { example } else { sometimes_recased(example, &mut random) });
    }
    examples
}

fn evaluation_words(stage: Stage) -> HashSet<String> {
    use evaluation::corpus::{generate, generate_attributes, generate_chat_secrets, generate_secrets, generate_prompts, generate_languages, generate_replies, generate_tool_definitions, Split};
    let mut words = HashSet::new();
    for split in [Split::Dev, Split::Test, Split::HeldOut] {
        let makers = [generate, generate_prompts, generate_attributes, generate_tool_definitions, generate_languages, generate_replies, generate_secrets, generate_chat_secrets];
        let count = if stage == Stage::Names { FIRST_STAGE_MAKERS } else { makers.len() };
        for make in &makers[..count] {
            for item in make(split, EVALUATION_SEED, EVALUATION_TEXTS) {
                words.extend(item.text.to_lowercase().split(|character: char| !character.is_alphanumeric()).map(String::from));
            }
        }
    }
    words
}

pub fn generate_from_vocabulary(stage: Stage, vocabulary: &str, seed: u64, count: usize, id_prefix: &str) -> Vec<Example> {
    let mut withheld = evaluation_words(stage);
    withheld.extend(LATIN_ORIGINS.iter().flat_map(|origin| origin.given.iter().chain(origin.family)).flat_map(|name| name_words(name)));
    let words: Vec<&str> = vocabulary
        .lines()
        .filter(|word| word.len() >= SHORTEST_VOCABULARY_WORD && word.bytes().all(|byte| byte.is_ascii_lowercase()) && !withheld.contains(*word))
        .collect();
    let vocabulary_family = families_of(stage).len();
    let mut random = SplitMix64::new(seed);
    (0..count)
        .map(|index| {
            let mut text = String::new();
            let template = *random.pick(VOCABULARY_TEXT);
            for_each_piece(template, |piece| match piece {
                Piece::Literal(literal) => text.push_str(literal),
                Piece::Slot("word") => text.push_str(random.pick(&words)),
                Piece::Slot("Word") => text.push_str(&capitalized(random.pick(&words))),
                Piece::Slot("WORD") => text.push_str(&random.pick(&words).to_uppercase()),
                Piece::Slot(other) => text.push_str(&noise(other, &mut random)),
            });
            Example { id: format!("{id_prefix}-{index:06}"), family: vocabulary_family, text, spans: Vec::new() }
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
        let _ = write!(line, "{{\"start\":{},\"end\":{},\"entity\":\"{}\"}}", span.start, span.end, span.entity);
    }
    line.push_str("]}");
    line
}
