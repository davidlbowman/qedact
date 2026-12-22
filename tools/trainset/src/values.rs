use crate::people::Pools;
use crate::templates::*;
use random::SplitMix64;

const MONTH_NAMES: &[&str] = &["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

pub fn record_number(random: &mut SplitMix64) -> String {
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

pub fn street(pools: &Pools, random: &mut SplitMix64) -> String {
    let direction = if random.percent_chance(25) { format!("{} ", random.pick(&["N", "S", "E", "W", "SE", "North"])) } else { String::new() };
    let unit = match random.below(5) {
        0 => format!(" Apt {}", random.between(1, 40)),
        1 => format!(", Unit {}", random.uppercase_letters(1)),
        _ => String::new(),
    };
    format!("{} {direction}{} {}{unit}", random.between(2, 19999), random.pick(&pools.streets), random.pick(&pools.street_kinds))
}

pub fn any_phone(random: &mut SplitMix64) -> String {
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

fn date_between(random: &mut SplitMix64, first_year: u64, last_year: u64) -> (u64, u64, u64) {
    (random.between(first_year, last_year), random.between(1, 12), random.between(1, 28))
}

pub fn compact_date(random: &mut SplitMix64) -> String {
    let (year, month, day) = date_between(random, 2019, 2031);
    format!("{year}{month:02}{day:02}")
}

pub fn personal_date(random: &mut SplitMix64, first_year: u64, last_year: u64) -> String {
    let (year, month, day) = date_between(random, first_year, last_year);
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
    let (year, month, day) = date_between(random, 2024, 2031);
    let (hour, minute, second) = (random.below(24), random.below(60), random.below(60));
    match random.below(3) {
        0 => format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{}Z", random.digits(3)),
        1 => format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02},{}", random.digits(3)),
        _ => format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}+00:00"),
    }
}

fn words_of(slot: &str) -> Option<&'static [&'static str]> {
    Some(match slot {
        "level" => LEVELS,
        "service" => SERVICES,
        "host" => HOSTS,
        "region" => REGIONS,
        "infrastructure_name" => INFRASTRUCTURE_NAMES,
        "library" => LIBRARIES,
        "module" => MODULES,
        "function" => FUNCTIONS,
        "package" => PACKAGES,
        "class" => CLASSES,
        "method" => METHODS,
        "exception" => EXCEPTIONS,
        "bait" => BAIT,
        "font" => FONTS,
        "algorithm" => ALGORITHMS,
        "brand" => BRANDS,
        "product_word" => PRODUCT_WORDS,
        "table" => TABLES,
        "queue" => QUEUES,
        "job" => JOBS,
        "flag_name" => FLAG_NAMES,
        "panel" => PANELS,
        "flag" => FLAGS,
        "language" => LANGUAGES,
        "reason" => REASONS,
        "plan" => PLANS,
        "status_word" => STATUS_WORDS,
        "scope" => SCOPES,
        "priority_word" => PRIORITY_WORDS,
        "template_name" => TEMPLATE_NAMES,
        "relationship" => RELATIONSHIPS,
        "gender" => GENDERS,
        "field" => FIELDS,
        "asset" => ASSETS,
        "bucket" => BUCKETS,
        "auth_method" => AUTH_METHODS,
        "role" => ROLES,
        "command" => COMMANDS,
        "door" => DOORS,
        "complaint" => COMPLAINTS,
        "symptom" => SYMPTOMS,
        "medication" => MEDICATIONS,
        "condition" => CONDITIONS,
        "code" => CODES,
        "http_method" => HTTP_METHODS,
        "http_status" => HTTP_STATUSES,
        "tool_name" => TOOL_NAMES,
        "specialty" => SPECIALTIES,
        "short_condition" => SHORT_CONDITIONS,
        "month_name" => MONTH_NAMES,
        "sex" => &["M", "F", "man", "woman", "male", "female"],
        "state_code" => STATE_CODES,
        "domain" => RESERVED_DOMAINS,
        "dose" => DOSES,
        "frequency" => FREQUENCIES,
        "allergen" => ALLERGENS,
        "constant" => STATES,
        _ => return None,
    })
}

pub fn noise(slot: &str, random: &mut SplitMix64) -> String {
    if let Some(words) = words_of(slot) {
        return random.pick(words).to_string();
    }
    match slot {
        "event_time" => event_time(random),
        "event_date" => {
            let (year, month, day) = date_between(random, 2024, 2031);
            format!("{year}-{month:02}-{day:02}")
        }
        "event_clock" => format!("{:02}:{:02}:{:02}", random.below(24), random.below(60), random.below(60)),
        "clock" => format!("{}:{:02} {}", random.between(1, 12), random.below(4) * 15, random.pick(&["AM", "PM"])),
        "epoch_seconds" => format!("17{}", random.digits(8)),
        "milliseconds" => random.digits(3),
        "priority" => random.between(8, 191).to_string(),
        "pid" => random.between(100, 65000).to_string(),
        "version" => format!("{}.{}.{}", random.below(5), random.below(30), random.below(20)),
        "number" => random.between(10, 99999).to_string(),
        "small" => random.between(1, 9).to_string(),
        "minutes" => random.between(2, 59).to_string(),
        "digits1" => random.digits(1),
        "digits2" => random.digits(2),
        "amount" => format!("{}.{}", random.between(1, 4000), random.digits(2)),
        "hex8" => random.hex_digits(8),
        "month_short" => random.pick(MONTH_NAMES)[..3].to_string(),
        "event_year" => random.between(2022, 2031).to_string(),
        "event_month" => format!("{}-{:02}", random.between(2022, 2031), random.between(1, 12)),
        "big_number" => random.between(1_000_000, 99_999_999).to_string(),
        "digits_five" => random.between(10000, 99999).to_string(),
        "age" => random.between(18, 95).to_string(),
        "systolic" => random.between(95, 185).to_string(),
        "diastolic" => random.between(55, 110).to_string(),
        "uuid" => format!("{}-{}-4{}-a{}-{}", random.hex_digits(8), random.hex_digits(4), random.hex_digits(3), random.hex_digits(3), random.hex_digits(12)),
        "thread" => format!("T-{}", random.hex_digits(6)),
        "desk" => random.uppercase_letters(1),
        "ip" => format!("10.{}.{}.{}", random.below(256), random.below(256), random.between(1, 254)),
        "class_name" => identifier_words(random).concat(),
        "method_name" => format!("{}{}", random.pick(METHOD_VERBS), identifier_words(random).concat()),
        "lower_camel_name" => {
            let words = identifier_words(random);
            format!("{}{}", words[0].to_lowercase(), words[1..].concat())
        }
        "snake_name" => identifier_words(random).iter().map(|word| word.to_lowercase()).collect::<Vec<_>>().join("_"),
        "kebab_name" => identifier_words(random).iter().map(|word| word.to_lowercase()).collect::<Vec<_>>().join("-"),
        "column" => format!("{}_{}", random.pick(IDENTIFIER_WORDS).to_lowercase(), random.pick(&["id", "at", "status", "count", "code", "kind"])),
        unknown => unknown.to_string(),
    }
}

fn identifier_words(random: &mut SplitMix64) -> Vec<&'static str> {
    let count = random.between(1, 3) as usize;
    (0..count).map(|_| *random.pick(IDENTIFIER_WORDS)).collect()
}
