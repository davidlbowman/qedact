use crate::names::{LatinOrigin, NativeScript, CITIES, COUNTRIES, LATIN_ORIGINS, NATIVE_SCRIPTS};
use crate::templates::{MORE_STREET_KINDS, MORE_STREET_NAMES, STREET_KINDS, STREET_NAMES};
use crate::Stage;
use random::SplitMix64;
use std::collections::HashSet;

const NATIVE_PERCENT_OF_PEOPLE: u64 = 20;

pub struct Person {
    pub given: String,
    pub family: String,
    family_name_first: bool,
    separator: &'static str,
    is_latin: bool,
}

type NativeNames = (&'static NativeScript, Vec<&'static str>, Vec<&'static str>);

pub struct Pools {
    latin: Vec<(Vec<&'static str>, Vec<&'static str>, u64)>,
    native: Vec<NativeNames>,
    pub cities: Vec<&'static str>,
    pub streets: Vec<&'static str>,
    pub street_kinds: Vec<&'static str>,
    pub countries: Vec<&'static str>,
    pub excluded: HashSet<String>,
}

fn excluded_words() -> HashSet<String> {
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

pub fn initial_of(name: &str) -> String {
    name.chars().next().map(String::from).unwrap_or_default()
}

pub fn is_clean(name: &str, excluded: &HashSet<String>) -> bool {
    name_words(name).iter().all(|word| !excluded.contains(word))
}

impl Pools {
    pub fn new(stage: Stage) -> Pools {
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
            Stage::Styles | Stage::Forms => (clean(&[STREET_NAMES, MORE_STREET_NAMES].concat()), [STREET_KINDS, MORE_STREET_KINDS].concat()),
        };
        Pools { latin, native, cities, streets, street_kinds, countries, excluded }
    }

    pub fn latin_person(&self, random: &mut SplitMix64) -> Person {
        let (given, family, family_name_first_percent) = random.pick(&self.latin);
        Person {
            given: random.pick(given).to_string(),
            family: random.pick(family).to_string(),
            family_name_first: random.percent_chance(*family_name_first_percent),
            separator: " ",
            is_latin: true,
        }
    }

    pub fn person_of_script(&self, script_name: &str, random: &mut SplitMix64) -> Person {
        let of_script = self.native.iter().find(|(script, _, _)| script.name == script_name).expect("a script with names");
        Pools::person_from(of_script, random)
    }

    pub fn person(&self, random: &mut SplitMix64) -> Person {
        if random.percent_chance(NATIVE_PERCENT_OF_PEOPLE) { self.native_person(random) } else { self.latin_person(random) }
    }

    pub fn native_person(&self, random: &mut SplitMix64) -> Person {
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
    pub fn full(&self) -> String {
        if self.family_name_first {
            format!("{}{}{}", self.family, self.separator, self.given)
        } else {
            format!("{}{}{}", self.given, self.separator, self.family)
        }
    }

    pub fn styled(&self, random: &mut SplitMix64) -> String {
        if !self.is_latin {
            return self.full();
        }
        let initial = initial_of(&self.given);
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

    pub fn handle(&self, random: &mut SplitMix64) -> String {
        let given = ascii_fold(&self.given);
        let family = ascii_fold(&self.family);
        let initial = initial_of(&given);
        match random.below(9) {
            0 => format!("{given}.{family}"),
            1 => format!("{initial}{family}"),
            2 | 8 => format!("{given}{}", &family[..family.len().min(1)]),
            3 => format!("{given}_{family}"),
            4 => format!("{family}.{given}"),
            5 => format!("{given}{family}{}", random.between(1, 99)),
            7 => format!("{given}-{family}"),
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
