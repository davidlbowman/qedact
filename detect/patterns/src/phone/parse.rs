//! libphonenumber's `parse` and `is_valid_number`, as python-phonenumbers writes them, without
//! RFC 3966 `phone-context` (a matched candidate cannot hold one).

use regex::Regex;

use super::metadata::{Metadata, Region, FIXED_LINE, MOBILE, NON_GEO};
use super::{digit_value, is_plus};

const MIN_NSN: usize = 2;
const MAX_NSN: usize = 17;
const MAX_INPUT: usize = 250;

/// Where a number's country calling code came from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Source {
    Plus,
    Idd,
    WithoutPlus,
    DefaultCountry,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub country_code: u32,
    /// The national significant number, leading zeros kept.
    pub national: String,
    pub extension: Option<String>,
    pub source: Source,
}

/// A candidate as far as parsing goes before it needs a region.
pub struct Prepared {
    national: String,
    extension: Option<String>,
}

/// The regexes that parsing needs.
pub struct Parser {
    viable: Regex,
    extension: Regex,
}

/// How the length of a national number fares against a region's lengths.
#[derive(PartialEq)]
enum Length {
    Possible,
    LocalOnly,
    TooShort,
    TooLong,
    Invalid,
}

/// Failures that change what parsing does next; every other failure is `Fail::Other`.
#[derive(PartialEq, Debug)]
enum Fail {
    InvalidCountryCode,
    Other,
}

impl Parser {
    pub fn new() -> Parser {
        let punct = super::VALID_PUNCTUATION;
        let extension = super::extension_pattern(true);
        // As in Python, the extension belongs to the second alternative alone.
        let viable = format!(r"(?i)\d{{{MIN_NSN}}}|[+＋]*(?:[{punct}*]*\d){{3,}}[{punct}*A-Za-z\d]*(?:{extension})?");
        Parser { viable: super::compile(&viable), extension: super::compile(&format!("(?i)(?:{extension})$")) }
    }

    /// `parse(number, region, keep_raw_input=True)`; `None` where Python raises. A region of
    /// `None` is Python's unknown region, which needs a leading plus.
    pub fn parse(&self, meta: &Metadata, number: &str, region: Option<&Region>) -> Option<Number> {
        self.finish(meta, &self.prepare(number)?, region)
    }

    /// The part of parsing that no region affects: the number's text without what comes
    /// before and after it, and its extension.
    pub fn prepare(&self, number: &str) -> Option<Prepared> {
        if number.chars().count() > MAX_INPUT {
            return None;
        }
        let national = extract_possible_number(number);
        if !self.is_viable(national) {
            return None;
        }
        let (extension, national) = self.strip_extension(national);
        Some(Prepared { national: national.to_string(), extension })
    }

    /// The rest of parsing, for a region.
    pub fn finish(&self, meta: &Metadata, prepared: &Prepared, region: Option<&Region>) -> Option<Number> {
        let national = prepared.national.as_str();
        if region.is_none() && !national.starts_with(is_plus) {
            return None;
        }
        let (mut code, mut normalized, source) = match self.extract_country_code(meta, national, region) {
            Ok(found) => found,
            Err(Fail::InvalidCountryCode) if national.starts_with(is_plus) => {
                let rest = national.trim_start_matches(is_plus);
                let found = self.extract_country_code(meta, rest, region).ok()?;
                if found.0 == 0 {
                    return None;
                }
                found
            }
            Err(_) => return None,
        };
        let mut metadata = region;
        if code != 0 {
            let main = meta.main_region(code)?;
            if Some(main) != region.map(|r| r.id) {
                metadata = meta.region_or_code(code, main);
                metadata?;
            }
        } else {
            normalized.push_str(&self.normalize(national));
            if let Some(r) = region {
                // Too short for any number of the calling code: Python goes on, to find it invalid.
                if normalized.len() < meta.shortest(r.country_code) {
                    return None;
                }
                code = r.country_code;
            }
        }
        if normalized.len() < MIN_NSN {
            return None;
        }
        if let Some(m) = metadata {
            let (potential, _) = strip_national_prefix(&normalized, m);
            if matches!(test_length(&potential, m), Length::Possible | Length::TooLong) {
                normalized = potential;
            }
        }
        if normalized.len() < MIN_NSN || normalized.len() > MAX_NSN {
            return None;
        }
        Some(Number { country_code: code, national: normalized, extension: prepared.extension.clone(), source })
    }

    fn is_viable(&self, number: &str) -> bool {
        number.chars().count() >= MIN_NSN && self.viable.is_full_match(number)
    }

    /// `_maybe_strip_extension`.
    fn strip_extension<'a>(&self, number: &'a str) -> (Option<String>, &'a str) {
        if let Some(groups) = self.extension.captures_at(number, 0) {
            if let Some((start, _)) = groups[0] {
                if self.is_viable(&number[..start]) {
                    if let Some(&Some((a, b))) = groups[1..].iter().find(|g| g.is_some()) {
                        return (Some(number[a..b].to_string()), &number[..start]);
                    }
                }
            }
        }
        (None, number)
    }

    /// `_maybe_extract_country_code`: the code, the national number after it if there was one,
    /// and where it came from.
    fn extract_country_code(&self, meta: &Metadata, number: &str, region: Option<&Region>) -> Result<(u32, String, Source), Fail> {
        if number.is_empty() {
            return Ok((0, String::new(), Source::DefaultCountry));
        }
        let (source, full) = if number.starts_with(is_plus) {
            (Source::Plus, self.normalize(number.trim_start_matches(is_plus)))
        } else {
            let normalized = self.normalize(number);
            match region.and_then(|r| r.international_prefix.as_ref()).and_then(|idd| idd.captures_prefix(&normalized)) {
                Some(groups) => {
                    let end = groups[0].map(|g| g.1).unwrap_or(0);
                    let next = normalized[end..].chars().find_map(digit_value);
                    if next == Some(0) { (Source::DefaultCountry, normalized) } else { (Source::Idd, normalized[end..].to_string()) }
                }
                None => (Source::DefaultCountry, normalized),
            }
        };
        if source != Source::DefaultCountry {
            if full.len() <= MIN_NSN {
                return Err(Fail::Other);
            }
            if !full.starts_with('0') {
                for n in 1..=full.len().min(3) {
                    let code: u32 = full[..n].parse().unwrap_or(0);
                    if meta.is_code(code) {
                        return Ok((code, full[n..].to_string(), source));
                    }
                }
            }
            return Err(Fail::InvalidCountryCode);
        }
        if let Some(m) = region {
            let code = m.country_code.to_string();
            if let (Some(rest), Some(general)) = (full.strip_prefix(code.as_str()), m.general()) {
                let (potential, _) = strip_national_prefix(rest, m);
                if (!general.matches_pattern(&full) && general.matches_pattern(&potential)) || test_length(&full, m) == Length::TooLong {
                    return Ok((m.country_code, potential, Source::WithoutPlus));
                }
            }
        }
        Ok((0, String::new(), Source::DefaultCountry))
    }

    /// `_normalize`: letters become keypad digits if there are three or more, else digits only.
    fn normalize(&self, number: &str) -> String {
        // Python's `(?:.*?[A-Za-z]){3}.*`, matched in full.
        if number.chars().filter(char::is_ascii_alphabetic).count() >= 3 && !number.contains('\n') {
            number
                .chars()
                .filter_map(|c| match c.to_ascii_uppercase() {
                    d @ '0'..='9' => Some(d),
                    l @ 'A'..='Z' => Some(keypad(l)),
                    _ => None,
                })
                .collect()
        } else {
            digits_only(number)
        }
    }
}

/// The digit that a letter stands for on a phone's keypad.
fn keypad(letter: char) -> char {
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

/// `normalize_digits_only`: the decimal digits of any script, as ASCII.
pub fn digits_only(number: &str) -> String {
    number.chars().filter_map(digit_value).filter_map(|d| char::from_digit(d, 10)).collect()
}

/// `_extract_possible_number`: from the first plus or digit, without trailing punctuation or a
/// second number.
fn extract_possible_number(number: &str) -> &str {
    let Some(start) = number.char_indices().find(|&(_, c)| is_plus(c) || digit_value(c).is_some()).map(|(i, _)| i) else {
        return "";
    };
    let number = super::trim_unwanted_end(&number[start..]);
    super::trim_second_number(number)
}

/// `_maybe_strip_national_prefix_carrier_code`: the number without its national prefix, and
/// whether one came off.
pub fn strip_national_prefix(number: &str, m: &Region) -> (String, bool) {
    let unchanged = (number.to_string(), false);
    let Some(prefix) = &m.national_prefix_for_parsing else { return unchanged };
    if number.is_empty() {
        return unchanged;
    }
    let Some(groups) = prefix.captures_prefix(number) else { return unchanged };
    let end = groups[0].map(|g| g.1).unwrap_or(0);
    let viable_before = m.general().map(|g| g.matches_pattern(number)).unwrap_or(false);
    let last_group = if groups.len() > 1 { groups[groups.len() - 1] } else { None };
    let stripped = match (m.transform, last_group) {
        (Some(rule), Some(_)) if !rule.is_empty() => format!("{}{}", expand(rule, number, &groups), &number[end..]),
        _ => number[end..].to_string(),
    };
    let viable_after = m.general().map(|g| g.matches_pattern(&stripped)).unwrap_or(false);
    if viable_before && !viable_after {
        return unchanged;
    }
    (stripped, true)
}

/// Expands `\1` and the like in a replacement, as `re.sub` does.
fn expand(rule: &str, text: &str, groups: &[Option<(usize, usize)>]) -> String {
    let mut out = String::new();
    let mut chars = rule.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(d) = chars.peek().and_then(|d| d.to_digit(10)) {
                chars.next();
                if let Some(Some((a, b))) = groups.get(d as usize) {
                    out.push_str(&text[*a..*b]);
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// `_test_number_length` for an unknown type: against the region's general lengths.
fn test_length(number: &str, m: &Region) -> Length {
    let Some(general) = m.general() else { return Length::Invalid };
    let n = number.len();
    if general.local_only_lengths.contains(&n) {
        return Length::LocalOnly;
    }
    let Some(&min) = general.possible_lengths.first() else { return Length::Invalid };
    let max = general.possible_lengths.iter().copied().max().unwrap_or(min);
    if n == min || general.possible_lengths[1..].contains(&n) {
        Length::Possible
    } else if n < min {
        Length::TooShort
    } else if n > max {
        Length::TooLong
    } else {
        Length::Invalid
    }
}

/// `is_valid_number`.
pub fn is_valid(meta: &Metadata, number: &Number) -> bool {
    let Some(regions) = meta.regions_of(number.country_code) else { return false };
    let region = if regions.len() == 1 {
        Some(regions[0])
    } else {
        regions.iter().copied().find(|&id| match meta.region(id) {
            None => false,
            Some(m) => match &m.leading_digits {
                Some(leading) => leading.captures_prefix(&number.national).is_some(),
                None => has_type(&number.national, m),
            },
        })
    };
    let Some(id) = region else { return false };
    match meta.region_or_code(number.country_code, id) {
        Some(m) if id == NON_GEO || m.country_code == number.country_code => has_type(&number.national, m),
        _ => false,
    }
}

/// Whether `_number_type_helper` finds a type other than `UNKNOWN`.
fn has_type(national: &str, m: &Region) -> bool {
    let matches = |kind: usize| m.desc(kind).map(|d| d.matches(national)).unwrap_or(false);
    if !matches(0) {
        return false;
    }
    (1..=FIXED_LINE).any(matches) || (!m.same_mobile_and_fixed_line && matches(MOBILE))
}

/// `_is_national_prefix_present_if_required`, given the candidate the number came from.
pub fn national_prefix_present_if_required(meta: &Metadata, number: &Number, raw: &str) -> bool {
    if number.source != Source::DefaultCountry {
        return true;
    }
    let Some(m) = meta.main_region(number.country_code).and_then(|id| meta.region(id)) else { return true };
    let format = m.formats.iter().find(|f| {
        f.leading_digits.as_ref().map(|l| l.captures_prefix(&number.national).is_some()).unwrap_or(true)
            && f.pattern.is_full_match(&number.national)
    });
    let Some(format) = format else { return true };
    let Some(rule) = format.national_prefix_rule.filter(|r| !r.is_empty()) else { return true };
    if format.national_prefix_optional || matches!(rule, "\\1" | "(\\1)" | "(\\1" | "\\1)") {
        return true;
    }
    strip_national_prefix(&digits_only(raw), m).1
}

/// `is_number_match(number, text) == NSN_MATCH`, which `_contains_only_valid_x_chars` asks of
/// what follows a doubled `x`.
pub fn is_nsn_match(parser: &Parser, meta: &Metadata, number: &Number, text: &str) -> bool {
    // With a plus, the text parses with no region, and then only an exact match is possible,
    // which is not an NSN match.
    if parser.parse(meta, text, None).is_some() {
        return false;
    }
    let Some(region) = meta.main_region(number.country_code).and_then(|id| meta.region(id)) else { return false };
    match parser.parse(meta, text, Some(region)) {
        Some(other) => other.country_code == number.country_code && other.national == number.national && other.extension == number.extension,
        None => false,
    }
}
