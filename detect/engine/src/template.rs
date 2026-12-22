const SLOT_MARK: char = '\u{1}';
const UUID_LENGTH: usize = 36;
const UUID_DASHES: [usize; 4] = [8, 13, 18, 23];
const SHORTEST_HEX_ID: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub key: String,
    pub slots: Vec<(usize, usize)>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Boundary {
    Start,
    End,
}

fn is_uuid_at(bytes: &[u8], at: usize) -> bool {
    let Some(candidate) = bytes.get(at..at + UUID_LENGTH) else { return false };
    candidate.iter().enumerate().all(|(i, &byte)| if UUID_DASHES.contains(&i) { byte == b'-' } else { byte.is_ascii_hexdigit() })
}

pub fn is_uuid(token: &str) -> bool {
    token.len() == UUID_LENGTH && is_uuid_at(token.as_bytes(), 0)
}

fn is_alphanumeric_at(text: &str, at: usize) -> bool {
    text.get(at..).and_then(|rest| rest.chars().next()).is_some_and(char::is_alphanumeric)
}

fn is_alphanumeric_before(text: &str, at: usize) -> bool {
    text.get(..at).and_then(|head| head.chars().next_back()).is_some_and(char::is_alphanumeric)
}

pub fn is_hex_id(token: &[u8]) -> bool {
    token.len() >= SHORTEST_HEX_ID && token.iter().all(u8::is_ascii_hexdigit) && token.iter().any(u8::is_ascii_digit)
}

pub fn alphanumeric_tokens(text: &str) -> Vec<(usize, usize)> {
    let mut tokens = Vec::new();
    let mut token_start: Option<usize> = None;
    for (i, character) in text.char_indices() {
        match (character.is_alphanumeric(), token_start) {
            (true, None) => token_start = Some(i),
            (false, Some(start)) => {
                tokens.push((start, i));
                token_start = None;
            }
            _ => {}
        }
    }
    if let Some(start) = token_start {
        tokens.push((start, text.len()));
    }
    tokens
}

fn digit_runs(bytes: &[u8], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut i = start;
    while i < end {
        if bytes[i].is_ascii_digit() {
            let run_start = i;
            while i < end && bytes[i].is_ascii_digit() {
                i += 1;
            }
            runs.push((run_start, i));
        } else {
            i += 1;
        }
    }
    runs
}

pub fn slots(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut slots: Vec<(usize, usize)> = Vec::new();
    let mut tokens = alphanumeric_tokens(text).into_iter().peekable();
    while let Some((start, end)) = tokens.next() {
        let uuid_end = start + UUID_LENGTH;
        if is_uuid_at(bytes, start) && !is_alphanumeric_before(text, start) && !is_alphanumeric_at(text, uuid_end) {
            slots.push((start, uuid_end));
            while tokens.next_if(|&(next_start, _)| next_start < uuid_end).is_some() {}
        } else if is_hex_id(&bytes[start..end]) {
            slots.push((start, end));
        } else {
            slots.extend(digit_runs(bytes, start, end));
        }
    }
    slots
}

pub fn template(text: &str) -> Option<Template> {
    if text.contains(SLOT_MARK) {
        return None;
    }
    let slots = slots(text);
    if slots.is_empty() {
        return None;
    }
    let mut key = String::with_capacity(text.len());
    let mut copied_to = 0;
    for &(start, end) in &slots {
        key.push_str(&text[copied_to..start]);
        key.push(SLOT_MARK);
        copied_to = end;
    }
    key.push_str(&text[copied_to..]);
    Some(Template { key, slots })
}

pub fn map_offset(offset: usize, from_slots: &[(usize, usize)], to_slots: &[(usize, usize)], boundary: Boundary) -> usize {
    let (mut from_anchor, mut to_anchor) = (0, 0);
    for (&(start, end), &(to_start, to_end)) in from_slots.iter().zip(to_slots) {
        if offset <= start {
            break;
        }
        if offset < end {
            return if boundary == Boundary::End { to_end } else { to_start };
        }
        from_anchor = end;
        to_anchor = to_end;
    }
    to_anchor + (offset - from_anchor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_ids_fill_slots() {
        let first = template("slot 4812 booked in 31ms by 7f3a9c0e21 for 2ffb72e7-9e7b-47d0-9ea8-b10e8d69b771.").unwrap();
        let second = template("slot 7 booked in 1203ms by 00ab12cd99ef for 04cc3253-bd61-4519-aced-a048294aacf7.").unwrap();
        assert_eq!(first.key, second.key);
        assert_eq!(first.key, "slot \u{1} booked in \u{1}ms by \u{1} for \u{1}.");
        assert_eq!(first.slots[3], (43, 79));
    }

    #[test]
    fn letters_and_short_hex_words_stay_in_the_key() {
        assert_ne!(template("user jsmith42 logged in").unwrap().key, template("user admin42 logged in").unwrap().key);
        assert_ne!(template("order ORD-E25E0D by Dec 3").unwrap().key, template("order ORD-A11B0F by Dec 3").unwrap().key);
        assert_eq!(template("no slots here"), None);
        assert_eq!(template("Zoë 3").unwrap().key, "Zoë \u{1}");
    }

    #[test]
    fn offsets_move_slot_by_slot_and_snap_to_slot_bounds() {
        let first = template("seen 12 times on 2026-01-05 by Ada").unwrap();
        let second = template("seen 3 times on 2026-11-25 by Ada").unwrap();
        let map = |offset, boundary| map_offset(offset, &first.slots, &second.slots, boundary);
        assert_eq!(map(17, Boundary::Start), 16);
        assert_eq!(map(27, Boundary::End), 26);
        assert_eq!(map(31, Boundary::Start), 30);
        assert_eq!(map(34, Boundary::End), 33);
        assert_eq!(map(6, Boundary::Start), 5);
        assert_eq!(map(6, Boundary::End), 6);
        assert_eq!(map(0, Boundary::Start), 0);
    }
}
