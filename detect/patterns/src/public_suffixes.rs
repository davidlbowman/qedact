use std::collections::HashMap;

const RULE_FILES: [&str; 2] = [include_str!("public_suffixes_0.txt"), include_str!("public_suffixes_1.txt")];
const IDEOGRAPHIC_AND_FULLWIDTH_DOTS: [char; 3] = ['\u{3002}', '\u{ff0e}', '\u{ff61}'];

const PUNYCODE_BASE: u32 = 36;
const LOWEST_THRESHOLD: u32 = 1;
const HIGHEST_THRESHOLD: u32 = 26;
const FIRST_CODE_POINT: u32 = 128;
const FIRST_BIAS: u32 = 72;
const FIRST_DELTA_DAMPING: u32 = 700;
const BIAS_SKEW: u32 = 38;

pub struct PublicSuffixes {
    is_complete_rule_by_reversed_labels: HashMap<String, bool>,
}

impl PublicSuffixes {
    pub fn new() -> PublicSuffixes {
        let mut is_complete_rule_by_reversed_labels = HashMap::new();
        for rule in RULE_FILES.iter().flat_map(|file| file.lines()) {
            let labels: Vec<&str> = rule.split('.').rev().collect();
            for length in 1..=labels.len() {
                let is_complete_rule = length == labels.len();
                let entry = is_complete_rule_by_reversed_labels.entry(labels[..length].join(".")).or_insert(false);
                *entry = *entry || is_complete_rule;
            }
        }
        PublicSuffixes { is_complete_rule_by_reversed_labels }
    }

    pub fn has_registered_domain(&self, text: &str) -> bool {
        let labels: Vec<String> = host_of(text).split('.').map(normalized_label).collect();
        match self.public_suffix_start(&labels) {
            Some(start) => start > 0 && !labels[start - 1].is_empty(),
            None => false,
        }
    }

    fn public_suffix_start(&self, labels: &[String]) -> Option<usize> {
        let mut reversed_path = String::new();
        let mut suffix_start = None;
        let mut start = labels.len();
        while start > 0 {
            let label = &labels[start - 1];
            let extended = join_reversed(&reversed_path, label);
            if let Some(&is_complete_rule) = self.is_complete_rule_by_reversed_labels.get(&extended) {
                start -= 1;
                if is_complete_rule {
                    suffix_start = Some(start);
                }
                reversed_path = extended;
                continue;
            }
            if self.is_complete_rule_by_reversed_labels.contains_key(&join_reversed(&reversed_path, "*")) {
                let exception = join_reversed(&reversed_path, &format!("!{label}"));
                let wildcard_takes_label = !self.is_complete_rule_by_reversed_labels.contains_key(&exception);
                return Some(if wildcard_takes_label { start - 1 } else { start });
            }
            break;
        }
        suffix_start
    }
}

fn join_reversed(path: &str, label: &str) -> String {
    if path.is_empty() { label.to_string() } else { format!("{path}.{label}") }
}

fn normalized_label(text: &str) -> String {
    let lower = text.to_lowercase();
    match lower.strip_prefix("xn--").and_then(decode_punycode) {
        Some(decoded) => decoded.to_lowercase(),
        None => lower,
    }
}

fn decode_punycode(input: &str) -> Option<String> {
    let (basic, extended) = match input.rfind('-') {
        Some(dash) => (&input[..dash], &input[dash + 1..]),
        None => ("", input),
    };
    if !basic.is_ascii() {
        return None;
    }
    let mut output: Vec<char> = basic.chars().collect();
    let (mut code_point, mut position, mut bias) = (FIRST_CODE_POINT, 0u32, FIRST_BIAS);
    let mut digits = extended.bytes();
    let mut next = digits.next();
    while let Some(first) = next {
        let previous_position = position;
        let mut weight = 1u32;
        let mut threshold_offset = PUNYCODE_BASE;
        let mut encoded = first;
        loop {
            let digit = match encoded {
                b'a'..=b'z' => (encoded - b'a') as u32,
                b'0'..=b'9' => (encoded - b'0') as u32 + 26,
                _ => return None,
            };
            position = position.checked_add(digit.checked_mul(weight)?)?;
            let threshold = if threshold_offset <= bias {
                LOWEST_THRESHOLD
            } else if threshold_offset >= bias + HIGHEST_THRESHOLD {
                HIGHEST_THRESHOLD
            } else {
                threshold_offset - bias
            };
            if digit < threshold {
                break;
            }
            weight = weight.checked_mul(PUNYCODE_BASE - threshold)?;
            threshold_offset = threshold_offset.checked_add(PUNYCODE_BASE)?;
            encoded = digits.next()?;
        }
        let character_count = output.len() as u32 + 1;
        bias = adapt_bias(position - previous_position, character_count, previous_position == 0);
        code_point = code_point.checked_add(position / character_count)?;
        position %= character_count;
        output.insert(position as usize, char::from_u32(code_point)?);
        position += 1;
        next = digits.next();
    }
    Some(output.into_iter().collect())
}

fn adapt_bias(delta: u32, character_count: u32, is_first: bool) -> u32 {
    const DIGIT_RANGE: u32 = PUNYCODE_BASE - LOWEST_THRESHOLD;
    let mut delta = if is_first { delta / FIRST_DELTA_DAMPING } else { delta / 2 };
    delta += delta / character_count;
    let mut offset = 0;
    while delta > (DIGIT_RANGE * HIGHEST_THRESHOLD) / 2 {
        delta /= DIGIT_RANGE;
        offset += PUNYCODE_BASE;
    }
    offset + ((DIGIT_RANGE + 1) * delta) / (delta + BIAS_SKEW)
}

fn host_of(text: &str) -> &str {
    let rest = without_scheme(text);
    let rest = rest.split('/').next().unwrap_or("");
    let rest = rest.split('?').next().unwrap_or("");
    let rest = rest.split('#').next().unwrap_or("");
    let rest = match rest.rfind('@') {
        Some(at) => &rest[at + 1..],
        None => rest,
    };
    let host = rest.split(':').next().unwrap_or("").trim();
    host.trim_end_matches(|character| character == '.' || IDEOGRAPHIC_AND_FULLWIDTH_DOTS.contains(&character))
}

fn without_scheme(text: &str) -> &str {
    let Some(slashes) = text.find("//") else { return text };
    if slashes == 0 {
        return &text[2..];
    }
    let has_scheme = slashes >= 2
        && text.as_bytes()[slashes - 1] == b':'
        && text[..slashes - 1]
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'-' || byte == b'.');
    if has_scheme { &text[slashes + 2..] } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_registered_domains_as_tldextract_does() {
        let suffixes = PublicSuffixes::new();
        assert!(suffixes.has_registered_domain("a.b@example.com"));
        assert!(suffixes.has_registered_domain("x@Example.COM"));
        assert!(suffixes.has_registered_domain("me@sub.example.co.uk"));
        assert!(suffixes.has_registered_domain("u@www.ck"));
        assert!(suffixes.has_registered_domain("u@city.kawasaki.jp"));
        assert!(suffixes.has_registered_domain("u@example.xn--p1ai"));
        assert!(!suffixes.has_registered_domain("x@host.local"));
        assert!(!suffixes.has_registered_domain("x@a.b.c"));
        assert!(!suffixes.has_registered_domain("u@foo.ck"));
        assert!(!suffixes.has_registered_domain("u@1.2.3.4"));
        assert!(!suffixes.has_registered_domain("u@foo.com_bar"));
        assert!(!suffixes.has_registered_domain("a/b@example.com"));
    }

    #[test]
    fn decodes_punycode() {
        assert_eq!(decode_punycode("p1ai").as_deref(), Some("рф"));
        assert_eq!(decode_punycode("mnchen-3ya").as_deref(), Some("münchen"));
    }
}
