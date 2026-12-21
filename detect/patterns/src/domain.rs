//! `EmailRecognizer.validate_result`: `tldextract` must find a registered domain, that is a label
//! followed by a public suffix of the Public Suffix List (its ICANN part, as `tldextract` loads it
//! by default). `public_suffixes.txt` is the list that the old deployment's `tldextract` held.

use std::collections::HashMap;

pub struct Suffixes {
    /// Every rule's labels, last first and joined by dots, and each of their tails; whether a
    /// rule ends there.
    nodes: HashMap<String, bool>,
}

/// The ICANN section of the Public Suffix List, as tldextract 5.4 holds it, in parts small
/// enough for Rattle's constants.
const RULES: [&str; 2] = [include_str!("public_suffixes_0.txt"), include_str!("public_suffixes_1.txt")];

impl Suffixes {
    pub fn new() -> Suffixes {
        let mut nodes = HashMap::new();
        for rule in RULES.iter().flat_map(|part| part.lines()) {
            let labels: Vec<&str> = rule.split('.').rev().collect();
            for i in 1..=labels.len() {
                let key = labels[..i].join(".");
                let end = i == labels.len();
                let entry = nodes.entry(key).or_insert(false);
                *entry = *entry || end;
            }
        }
        Suffixes { nodes }
    }

    /// Whether `tldextract.extract(text).fqdn` is non-empty.
    pub fn has_registered_domain(&self, text: &str) -> bool {
        let host = netloc(text);
        let labels: Vec<String> = host.split('.').map(label).collect();
        match self.suffix_index(&labels) {
            Some(i) => i > 0 && !labels[i - 1].is_empty(),
            None => false,
        }
    }

    /// `suffix_index`: where the public suffix starts among `labels`, if there is one.
    fn suffix_index(&self, labels: &[String]) -> Option<usize> {
        let mut path = String::new();
        let mut suffix = None;
        let mut i = labels.len();
        while i > 0 {
            let label = &labels[i - 1];
            let key = if path.is_empty() { label.clone() } else { format!("{}.{}", path, label) };
            if let Some(&end) = self.nodes.get(&key) {
                i -= 1;
                if end {
                    suffix = Some(i);
                }
                path = key;
                continue;
            }
            let wildcard = if path.is_empty() { "*".to_string() } else { format!("{}.*", path) };
            if self.nodes.contains_key(&wildcard) {
                let exception = if path.is_empty() { format!("!{}", label) } else { format!("{}.!{}", path, label) };
                return Some(if self.nodes.contains_key(&exception) { i } else { i - 1 });
            }
            break;
        }
        suffix
    }
}

/// `_decode_punycode`: a label in lower case, and in Unicode if it is punycode. Python's `idna`
/// also checks IDNA 2008's rules, which this leaves out.
fn label(text: &str) -> String {
    let lower = text.to_lowercase();
    match lower.strip_prefix("xn--").and_then(punycode) {
        Some(decoded) => decoded.to_lowercase(),
        None => lower,
    }
}

/// Decodes punycode (RFC 3492).
fn punycode(input: &str) -> Option<String> {
    const BASE: u32 = 36;
    const T_MIN: u32 = 1;
    const T_MAX: u32 = 26;
    let (basic, extended) = match input.rfind('-') {
        Some(i) => (&input[..i], &input[i + 1..]),
        None => ("", input),
    };
    if !basic.is_ascii() {
        return None;
    }
    let mut out: Vec<char> = basic.chars().collect();
    let (mut n, mut i, mut bias) = (128u32, 0u32, 72u32);
    let mut digits = extended.bytes();
    let mut next = digits.next();
    while let Some(first) = next {
        let old = i;
        let mut w = 1u32;
        let mut k = BASE;
        let mut b = first;
        loop {
            let digit = match b {
                b'a'..=b'z' => (b - b'a') as u32,
                b'0'..=b'9' => (b - b'0') as u32 + 26,
                _ => return None,
            };
            i = i.checked_add(digit.checked_mul(w)?)?;
            let t = if k <= bias { T_MIN } else if k >= bias + T_MAX { T_MAX } else { k - bias };
            if digit < t {
                break;
            }
            w = w.checked_mul(BASE - t)?;
            k = k.checked_add(BASE)?;
            b = digits.next()?;
        }
        let points = out.len() as u32 + 1;
        bias = adapt(i - old, points, old == 0);
        n = n.checked_add(i / points)?;
        i %= points;
        out.insert(i as usize, char::from_u32(n)?);
        i += 1;
        next = digits.next();
    }
    Some(out.into_iter().collect())
}

/// Punycode's bias adaptation.
fn adapt(delta: u32, points: u32, first: bool) -> u32 {
    let mut delta = if first { delta / 700 } else { delta / 2 };
    delta += delta / points;
    let mut k = 0;
    while delta > (35 * 26) / 2 {
        delta /= 35;
        k += 36;
    }
    k + (36 * delta) / (delta + 38)
}

/// `tldextract`'s `lenient_netloc`: the host part of a URL-like text.
fn netloc(text: &str) -> &str {
    let rest = schemeless(text);
    let rest = rest.split('/').next().unwrap_or("");
    let rest = rest.split('?').next().unwrap_or("");
    let rest = rest.split('#').next().unwrap_or("");
    let rest = match rest.rfind('@') {
        Some(at) => &rest[at + 1..],
        None => rest,
    };
    let host = rest.split(':').next().unwrap_or("").trim();
    host.trim_end_matches(|c| c == '.' || c == '\u{3002}' || c == '\u{ff0e}' || c == '\u{ff61}')
}

/// `_schemeless_url`: the text after `scheme://`, or after a leading `//`.
fn schemeless(text: &str) -> &str {
    let Some(slashes) = text.find("//") else { return text };
    if slashes == 0 {
        return &text[2..];
    }
    let scheme_ok = slashes >= 2
        && text.as_bytes()[slashes - 1] == b':'
        && text[..slashes - 1].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.');
    if scheme_ok { &text[slashes + 2..] } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_registered_domains() {
        let s = Suffixes::new();
        assert!(s.has_registered_domain("a.b@example.com"));
        assert!(s.has_registered_domain("x@Example.COM"));
        assert!(s.has_registered_domain("me@sub.example.co.uk"));
        assert!(s.has_registered_domain("u@www.ck"));
        assert!(s.has_registered_domain("u@city.kawasaki.jp"));
        assert!(s.has_registered_domain("u@example.xn--p1ai"));
        assert_eq!(punycode("p1ai").as_deref(), Some("рф"));
        assert_eq!(punycode("mnchen-3ya").as_deref(), Some("münchen"));
        assert!(!s.has_registered_domain("x@host.local"));
        assert!(!s.has_registered_domain("x@a.b.c"));
        assert!(!s.has_registered_domain("u@foo.ck"));
        assert!(!s.has_registered_domain("u@1.2.3.4"));
        assert!(!s.has_registered_domain("u@foo.com_bar"));
        assert!(!s.has_registered_domain("a/b@example.com"));
    }
}
