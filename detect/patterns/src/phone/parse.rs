use regex::{Regex, Span};

use super::metadata::{Metadata, Region, FIXED_LINE, GENERAL, MOBILE, NON_GEOGRAPHIC_REGION};
use super::{digit_value, is_plus};

const MIN_NATIONAL_NUMBER_LENGTH: usize = 2;
const MAX_NATIONAL_NUMBER_LENGTH: usize = 17;
const MAX_INPUT_LENGTH: usize = 250;
const MAX_COUNTRY_CODE_DIGITS: usize = 3;
const MIN_LETTERS_FOR_VANITY_NUMBER: usize = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CountryCodeSource {
    Plus,
    InternationalDialingPrefix,
    WithoutPlus,
    DefaultCountry,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub country_code: u32,
    pub national: String,
    pub extension: Option<String>,
    pub country_code_source: CountryCodeSource,
}

pub struct Prepared {
    national: String,
    extension: Option<String>,
}

pub struct Parser {
    viable_number: Regex,
    extension_at_end: Regex,
}

#[derive(PartialEq)]
enum LengthCheck {
    Possible,
    LocalOnly,
    TooShort,
    TooLong,
    Invalid,
}

#[derive(PartialEq, Debug)]
enum CountryCodeError {
    InvalidCountryCode,
    TooShortAfterPrefix,
}

impl Parser {
    pub fn new() -> Parser {
        let punctuation = super::VALID_PUNCTUATION;
        let extension = super::extension_pattern(true);
        let viable_number = format!(
            r"(?i)\d{{{MIN_NATIONAL_NUMBER_LENGTH}}}|[+＋]*(?:[{punctuation}*]*\d){{3,}}[{punctuation}*A-Za-z\d]*(?:{extension})?"
        );
        Parser {
            viable_number: Regex::built_in(&viable_number),
            extension_at_end: Regex::built_in(&format!("(?i)(?:{extension})$")),
        }
    }

    pub fn parse(&self, metadata: &Metadata, number: &str, region: Option<&Region>) -> Option<Number> {
        self.finish(metadata, &self.prepare(number)?, region)
    }

    pub fn prepare(&self, number: &str) -> Option<Prepared> {
        if number.chars().count() > MAX_INPUT_LENGTH {
            return None;
        }
        let national = extract_possible_number(number);
        if !self.is_viable(national) {
            return None;
        }
        let (extension, national) = self.split_extension(national);
        Some(Prepared { national: national.to_string(), extension })
    }

    pub fn finish(&self, metadata: &Metadata, prepared: &Prepared, region: Option<&Region>) -> Option<Number> {
        let national = prepared.national.as_str();
        if region.is_none() && !national.starts_with(is_plus) {
            return None;
        }
        let (mut country_code, mut normalized, country_code_source) =
            match self.extract_country_code(metadata, national, region) {
                Ok(found) => found,
                Err(CountryCodeError::InvalidCountryCode) if national.starts_with(is_plus) => {
                    let without_plus = national.trim_start_matches(is_plus);
                    let found = self.extract_country_code(metadata, without_plus, region).ok()?;
                    if found.0 == 0 {
                        return None;
                    }
                    found
                }
                Err(_) => return None,
            };
        let mut number_region = region;
        if country_code != 0 {
            let main = metadata.main_region(country_code)?;
            if Some(main) != region.map(|region| region.id) {
                number_region = Some(metadata.region_for(country_code, main)?);
            }
        } else {
            normalized.push_str(&normalize(national));
            if let Some(region) = region {
                if normalized.len() < metadata.shortest_length(region.country_code) {
                    return None;
                }
                country_code = region.country_code;
            }
        }
        if normalized.len() < MIN_NATIONAL_NUMBER_LENGTH {
            return None;
        }
        if let Some(region) = number_region {
            let (without_prefix, _) = strip_national_prefix(&normalized, region);
            if matches!(check_length(&without_prefix, region), LengthCheck::Possible | LengthCheck::TooLong) {
                normalized = without_prefix;
            }
        }
        if !(MIN_NATIONAL_NUMBER_LENGTH..=MAX_NATIONAL_NUMBER_LENGTH).contains(&normalized.len()) {
            return None;
        }
        Some(Number { country_code, national: normalized, extension: prepared.extension.clone(), country_code_source })
    }

    fn is_viable(&self, number: &str) -> bool {
        number.chars().count() >= MIN_NATIONAL_NUMBER_LENGTH && self.viable_number.is_full_match(number)
    }

    fn split_extension<'number>(&self, number: &'number str) -> (Option<String>, &'number str) {
        let Some(groups) = self.extension_at_end.captures_at(number, 0) else { return (None, number) };
        let Some((extension_start, _)) = groups[0] else { return (None, number) };
        if !self.is_viable(&number[..extension_start]) {
            return (None, number);
        }
        match groups[1..].iter().flatten().next() {
            Some(&(start, end)) => (Some(number[start..end].to_string()), &number[..extension_start]),
            None => (None, number),
        }
    }

    fn extract_country_code(
        &self,
        metadata: &Metadata,
        number: &str,
        region: Option<&Region>,
    ) -> Result<(u32, String, CountryCodeSource), CountryCodeError> {
        let no_country_code = Ok((0, String::new(), CountryCodeSource::DefaultCountry));
        if number.is_empty() {
            return no_country_code;
        }
        let (source, full) = if number.starts_with(is_plus) {
            (CountryCodeSource::Plus, normalize(number.trim_start_matches(is_plus)))
        } else {
            strip_international_dialing_prefix(normalize(number), region)
        };
        if source != CountryCodeSource::DefaultCountry {
            if full.len() <= MIN_NATIONAL_NUMBER_LENGTH {
                return Err(CountryCodeError::TooShortAfterPrefix);
            }
            if !full.starts_with('0') {
                for digits in 1..=full.len().min(MAX_COUNTRY_CODE_DIGITS) {
                    let country_code: u32 = full[..digits].parse().unwrap_or(0);
                    if metadata.is_country_code(country_code) {
                        return Ok((country_code, full[digits..].to_string(), source));
                    }
                }
            }
            return Err(CountryCodeError::InvalidCountryCode);
        }
        if let Some(region) = region {
            let country_code = region.country_code.to_string();
            if let (Some(rest), Some(general)) = (full.strip_prefix(country_code.as_str()), region.general()) {
                let (without_prefix, _) = strip_national_prefix(rest, region);
                let country_code_was_dialed = (!general.matches_pattern(&full) && general.matches_pattern(&without_prefix))
                    || check_length(&full, region) == LengthCheck::TooLong;
                if country_code_was_dialed {
                    return Ok((region.country_code, without_prefix, CountryCodeSource::WithoutPlus));
                }
            }
        }
        no_country_code
    }
}

fn strip_international_dialing_prefix(normalized: String, region: Option<&Region>) -> (CountryCodeSource, String) {
    let prefix_match = region
        .and_then(|region| region.international_prefix.as_ref())
        .and_then(|prefix| prefix.captures_prefix(&normalized));
    let Some(groups) = prefix_match else { return (CountryCodeSource::DefaultCountry, normalized) };
    let end = groups[0].map(|(_, end)| end).unwrap_or(0);
    let next_digit = normalized[end..].chars().find_map(digit_value);
    if next_digit == Some(0) {
        (CountryCodeSource::DefaultCountry, normalized)
    } else {
        (CountryCodeSource::InternationalDialingPrefix, normalized[end..].to_string())
    }
}

fn normalize(number: &str) -> String {
    let letters = number.chars().filter(char::is_ascii_alphabetic).count();
    let is_vanity_number = letters >= MIN_LETTERS_FOR_VANITY_NUMBER && !number.contains('\n');
    if !is_vanity_number {
        return digits_only(number);
    }
    number
        .chars()
        .filter_map(|character| match character.to_ascii_uppercase() {
            digit @ '0'..='9' => Some(digit),
            letter @ 'A'..='Z' => Some(keypad_digit(letter)),
            _ => None,
        })
        .collect()
}

fn keypad_digit(letter: char) -> char {
    match letter {
        'A'..='C' => '2',
        'D'..='F' => '3',
        'G'..='I' => '4',
        'J'..='L' => '5',
        'M'..='O' => '6',
        'P'..='S' => '7',
        'T'..='V' => '8',
        _ => '9',
    }
}

pub fn digits_only(number: &str) -> String {
    number.chars().filter_map(digit_value).filter_map(|digit| char::from_digit(digit, 10)).collect()
}

fn extract_possible_number(number: &str) -> &str {
    let start = number.char_indices().find(|&(_, character)| is_plus(character) || digit_value(character).is_some());
    let Some((start, _)) = start else { return "" };
    super::trim_second_number(super::trim_unwanted_end(&number[start..]))
}

fn strip_national_prefix(number: &str, region: &Region) -> (String, bool) {
    let unchanged = || (number.to_string(), false);
    let Some(prefix) = &region.national_prefix_for_parsing else { return unchanged() };
    if number.is_empty() {
        return unchanged();
    }
    let Some(groups) = prefix.captures_prefix(number) else { return unchanged() };
    let end = groups[0].map(|(_, end)| end).unwrap_or(0);
    let is_viable = |candidate: &str| region.general().is_some_and(|general| general.matches_pattern(candidate));
    let last_group_matched = groups.len() > 1 && groups[groups.len() - 1].is_some();
    let stripped = match region.national_prefix_transform {
        Some(transform) if last_group_matched && !transform.is_empty() => {
            format!("{}{}", expand_group_references(transform, number, &groups), &number[end..])
        }
        _ => number[end..].to_string(),
    };
    if is_viable(number) && !is_viable(&stripped) {
        return unchanged();
    }
    (stripped, true)
}

fn expand_group_references(transform: &str, text: &str, groups: &[Option<Span>]) -> String {
    let mut expanded = String::new();
    let mut characters = transform.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\\' {
            if let Some(group) = characters.peek().and_then(|next| next.to_digit(10)) {
                characters.next();
                if let Some(Some((start, end))) = groups.get(group as usize) {
                    expanded.push_str(&text[*start..*end]);
                }
                continue;
            }
        }
        expanded.push(character);
    }
    expanded
}

fn check_length(number: &str, region: &Region) -> LengthCheck {
    let Some(general) = region.general() else { return LengthCheck::Invalid };
    let length = number.len();
    if general.local_only_lengths.contains(&length) {
        return LengthCheck::LocalOnly;
    }
    let Some(&min) = general.possible_lengths.first() else { return LengthCheck::Invalid };
    let max = general.possible_lengths.iter().copied().max().unwrap_or(min);
    if length == min || general.possible_lengths[1..].contains(&length) {
        LengthCheck::Possible
    } else if length < min {
        LengthCheck::TooShort
    } else if length > max {
        LengthCheck::TooLong
    } else {
        LengthCheck::Invalid
    }
}

pub fn is_valid(metadata: &Metadata, number: &Number) -> bool {
    let Some(regions) = metadata.regions_of(number.country_code) else { return false };
    let region_id = if regions.len() == 1 {
        Some(regions[0])
    } else {
        regions.iter().copied().find(|&id| match metadata.region(id) {
            None => false,
            Some(region) => match &region.leading_digits {
                Some(leading_digits) => leading_digits.captures_prefix(&number.national).is_some(),
                None => matches_a_number_type(&number.national, region),
            },
        })
    };
    let Some(id) = region_id else { return false };
    match metadata.region_for(number.country_code, id) {
        Some(region) if id == NON_GEOGRAPHIC_REGION || region.country_code == number.country_code => {
            matches_a_number_type(&number.national, region)
        }
        _ => false,
    }
}

fn matches_a_number_type(national: &str, region: &Region) -> bool {
    let matches = |number_type: usize| region.number_type(number_type).is_some_and(|pattern| pattern.matches(national));
    if !matches(GENERAL) {
        return false;
    }
    (GENERAL + 1..=FIXED_LINE).any(matches) || (!region.same_mobile_and_fixed_line && matches(MOBILE))
}

pub fn national_prefix_present_if_required(metadata: &Metadata, number: &Number, raw: &str) -> bool {
    if number.country_code_source != CountryCodeSource::DefaultCountry {
        return true;
    }
    let main_region = metadata.main_region(number.country_code).and_then(|id| metadata.region(id));
    let Some(region) = main_region else { return true };
    let format = region.formats.iter().find(|format| {
        let leading_digits_match = format
            .leading_digits
            .as_ref()
            .map(|leading_digits| leading_digits.captures_prefix(&number.national).is_some())
            .unwrap_or(true);
        leading_digits_match && format.pattern.is_full_match(&number.national)
    });
    let Some(format) = format else { return true };
    let Some(rule) = format.national_prefix_rule.filter(|rule| !rule.is_empty()) else { return true };
    let rule_has_no_prefix = matches!(rule, "\\1" | "(\\1)" | "(\\1" | "\\1)");
    if format.national_prefix_optional || rule_has_no_prefix {
        return true;
    }
    strip_national_prefix(&digits_only(raw), region).1
}

pub fn is_same_national_number(parser: &Parser, metadata: &Metadata, number: &Number, text: &str) -> bool {
    if parser.parse(metadata, text, None).is_some() {
        return false;
    }
    let main_region = metadata.main_region(number.country_code).and_then(|id| metadata.region(id));
    let Some(region) = main_region else { return false };
    match parser.parse(metadata, text, Some(region)) {
        Some(other) => {
            other.country_code == number.country_code && other.national == number.national && other.extension == number.extension
        }
        None => false,
    }
}
