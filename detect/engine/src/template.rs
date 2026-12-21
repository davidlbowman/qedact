//! Templates: telemetry repeats a few thousand messages with different numbers in them, so texts
//! that differ only in their digits and hex ids share one answer from the name models.
//!
//! A text's *runs* are the parts that vary: each run of ASCII digits, each UUID, and each hex id
//! of at least 8 characters with a digit in it. Its *key* is the text with each run replaced by
//! one mark, so `slot 4812 booked in 31ms` and `slot 77 booked in 9ms` share one. Names have no
//! digits, so every letter of a key's text is in its key: two texts with one key differ only in
//! runs, and the words around them are the same.
//!
//! The models' detections in one text map to another of its template run by run: an offset in
//! the text between runs moves with it, and one inside a run goes to that run's start, for the
//! start of a detection, or its end, for the end. So a detection that covers part of a run covers
//! all of the other text's run.

/// Stands for a run in a key. A text that has it isn't given a template.
const MARK: char = '\u{1}';

/// A text's template key, and the byte ranges of its runs, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub key: String,
    pub runs: Vec<(usize, usize)>,
}

fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

/// Whether `bytes` holds a UUID from `at`: 8-4-4-4-12 hex digits, with dashes.
fn uuid_at(bytes: &[u8], at: usize) -> bool {
    if at + 36 > bytes.len() {
        return false;
    }
    for i in 0..36 {
        let b = bytes[at + i];
        let ok = if i == 8 || i == 13 || i == 18 || i == 23 { b == b'-' } else { is_hex(b) };
        if !ok {
            return false;
        }
    }
    true
}

/// Whether the character that starts at byte `at`, or ends just before it, is a letter or digit.
fn word_char_at(text: &str, at: usize) -> bool {
    text.get(at..).and_then(|s| s.chars().next()).map_or(false, |c| c.is_alphanumeric())
}

fn word_char_before(text: &str, at: usize) -> bool {
    text.get(..at).and_then(|s| s.chars().next_back()).map_or(false, |c| c.is_alphanumeric())
}

/// The maximal runs of letters and digits in the text, as byte ranges.
pub fn tokens(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if c.is_alphanumeric() {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(s) = start {
            out.push((s, i));
            start = None;
        }
    }
    if let Some(s) = start {
        out.push((s, text.len()));
    }
    out
}

/// The runs of a text: UUIDs, hex ids, and runs of digits, in order and apart.
pub fn runs(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut toks = tokens(text).into_iter().peekable();
    while let Some((start, end)) = toks.next() {
        // A UUID spans five tokens.
        if uuid_at(bytes, start) && !word_char_before(text, start) && !word_char_at(text, start + 36) {
            out.push((start, start + 36));
            while let Some(&(s, _)) = toks.peek() {
                if s < start + 36 {
                    toks.next();
                } else {
                    break;
                }
            }
            continue;
        }
        let token = &bytes[start..end];
        if token.len() >= 8 && token.iter().all(|&b| is_hex(b)) && token.iter().any(|b| b.is_ascii_digit()) {
            out.push((start, end));
            continue;
        }
        let mut i = start;
        while i < end {
            if bytes[i].is_ascii_digit() {
                let from = i;
                while i < end && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                out.push((from, i));
            } else {
                i += 1;
            }
        }
    }
    out
}

/// The text's template, or `None` if it has no runs or holds the mark.
pub fn template(text: &str) -> Option<Template> {
    if text.contains(MARK) {
        return None;
    }
    let runs = runs(text);
    if runs.is_empty() {
        return None;
    }
    let mut key = String::with_capacity(text.len());
    let mut at = 0;
    for &(s, e) in &runs {
        key.push_str(&text[at..s]);
        key.push(MARK);
        at = e;
    }
    key.push_str(&text[at..]);
    Some(Template { key, runs })
}

/// Where offset `at` of a text whose runs are `from` falls in a text of the same template whose
/// runs are `to`. Inside a run, a start (`end` false) goes to the other run's start, and an end
/// to its end.
pub fn map(at: usize, from: &[(usize, usize)], to: &[(usize, usize)], end: bool) -> usize {
    let (mut before_from, mut before_to) = (0, 0);
    for (i, &(s, e)) in from.iter().enumerate() {
        if at <= s {
            return before_to + (at - before_from);
        }
        if at < e {
            return if end { to[i].1 } else { to[i].0 };
        }
        before_from = e;
        before_to = to[i].1;
    }
    before_to + (at - before_from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_ids_vary() {
        let a = template("slot 4812 booked in 31ms by 7f3a9c0e21 for 2ffb72e7-9e7b-47d0-9ea8-b10e8d69b771.").unwrap();
        let b = template("slot 7 booked in 1203ms by 00ab12cd99ef for 04cc3253-bd61-4519-aced-a048294aacf7.").unwrap();
        assert_eq!(a.key, b.key);
        assert_eq!(a.key, "slot \u{1} booked in \u{1}ms by \u{1} for \u{1}.");
        assert_eq!(a.runs[3], (43, 79));
    }

    #[test]
    fn letters_stay_in_the_key() {
        assert_ne!(template("user jsmith42 logged in").unwrap().key, template("user admin42 logged in").unwrap().key);
        // A short hex word is a word, not an id.
        assert_ne!(template("order ORD-E25E0D by Dec 3").unwrap().key, template("order ORD-A11B0F by Dec 3").unwrap().key);
        assert_eq!(template("no runs here"), None);
        assert_eq!(template("Zoë 3").unwrap().key, "Zoë \u{1}");
    }

    #[test]
    fn offsets_map_run_by_run() {
        let a = template("seen 12 times on 2026-01-05 by Ada").unwrap();
        let b = template("seen 3 times on 2026-11-25 by Ada").unwrap();
        // "2026-01-05" is 17..27 in a, and 16..26 in b; "Ada" 31..34 and 30..33.
        assert_eq!(map(17, &a.runs, &b.runs, false), 16);
        assert_eq!(map(27, &a.runs, &b.runs, true), 26);
        assert_eq!(map(31, &a.runs, &b.runs, false), 30);
        assert_eq!(map(34, &a.runs, &b.runs, true), 33);
        // Inside a run: to the other run's bounds.
        assert_eq!(map(6, &a.runs, &b.runs, false), 5);
        assert_eq!(map(6, &a.runs, &b.runs, true), 6);
        assert_eq!(map(0, &a.runs, &b.runs, false), 0);
    }
}
