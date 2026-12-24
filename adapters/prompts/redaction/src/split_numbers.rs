use engine::Hit;

const FEWEST_DIGITS: usize = 9;
const MOST_DIGITS: usize = 19;
const LONGEST_CONTEXT: usize = 80;
const LONGEST_INTERRUPTION: usize = 80;
const MOST_PIECES: usize = 4;
const JOINERS: &[&str] = &["", "-"];
const NUMBER_ENTITIES: &[&str] = &["US_SSN", "US_ITIN", "PHONE_NUMBER", "CREDIT_CARD", "MEDICAL_RECORD_NUMBER", "US_BANK_NUMBER", "IBAN_CODE", "ID"];

#[derive(Clone, Debug, PartialEq)]
struct Fragment {
    text: usize,
    start: usize,
    end: usize,
}

pub struct SplitNumber {
    fragments: Vec<Fragment>,
    pub joined: String,
    places: Vec<(usize, usize)>,
}

fn is_number_byte(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b'-' | b'.' | b' ' | b'(' | b')' | b'+')
}

fn has_digit(text: &str) -> bool {
    text.bytes().any(|byte| byte.is_ascii_digit())
}

fn trailing_number(text: &str) -> Option<(usize, usize)> {
    let end = text.trim_end().len();
    let start = end - text[..end].bytes().rev().take_while(|&byte| is_number_byte(byte)).count();
    let start = start + text[start..end].len() - text[start..end].trim_start().len();
    let is_whole = !text[..start].ends_with(char::is_alphanumeric);
    (is_whole && has_digit(&text[start..end])).then_some((start, end))
}

fn leading_number(text: &str) -> Option<(usize, usize)> {
    let start = text.len() - text.trim_start().len();
    let length = text[start..].bytes().take_while(|&byte| is_number_byte(byte)).count();
    let end = start + text[start..start + length].trim_end().len();
    let is_whole = !text[end..].starts_with(char::is_alphanumeric);
    (is_whole && has_digit(&text[start..end])).then_some((start, end))
}

fn next_number<Text: AsRef<str>>(texts: &[Text], after: usize) -> Option<Fragment> {
    let candidate = |index: usize| {
        let (start, end) = leading_number(texts.get(index)?.as_ref())?;
        Some(Fragment { text: index, start, end })
    };
    candidate(after + 1).or_else(|| {
        let interruption = texts.get(after + 1)?.as_ref();
        (interruption.len() <= LONGEST_INTERRUPTION && !has_digit(interruption)).then(|| candidate(after + 2)).flatten()
    })
}

fn joined<Text: AsRef<str>>(texts: &[Text], fragments: &[Fragment], joiner: &str) -> SplitNumber {
    let first = &fragments[0];
    let before = &texts[first.text].as_ref()[..first.start];
    let mut context_start = before.len().saturating_sub(LONGEST_CONTEXT);
    while !before.is_char_boundary(context_start) {
        context_start += 1;
    }
    let mut text = before[context_start..].to_string();
    let mut places = Vec::new();
    for fragment in fragments {
        let digits = &texts[fragment.text].as_ref()[fragment.start..fragment.end];
        let touches_a_separator = digits.starts_with(['-', '.']) || text.ends_with(['-', '.']);
        if !places.is_empty() && !touches_a_separator {
            text.push_str(joiner);
        }
        places.push((text.len(), text.len() + digits.len()));
        text.push_str(digits);
    }
    SplitNumber { fragments: fragments.to_vec(), joined: text, places }
}

pub fn split_numbers<Text: AsRef<str>>(texts: &[Text]) -> Vec<SplitNumber> {
    let mut found = Vec::new();
    for index in 0..texts.len() {
        let Some((start, end)) = trailing_number(texts[index].as_ref()) else { continue };
        let mut fragments = vec![Fragment { text: index, start, end }];
        while fragments.len() < MOST_PIECES {
            let last = &fragments[fragments.len() - 1];
            let is_first = fragments.len() == 1;
            if !is_first && last.end < texts[last.text].as_ref().trim_end().len() {
                break;
            }
            let Some(next) = next_number(texts, last.text) else { break };
            fragments.push(next);
            let digits: usize = fragments.iter().map(|fragment| texts[fragment.text].as_ref()[fragment.start..fragment.end].bytes().filter(u8::is_ascii_digit).count()).sum();
            if (FEWEST_DIGITS..=MOST_DIGITS).contains(&digits) {
                found.extend(JOINERS.iter().map(|joiner| joined(texts, &fragments, joiner)));
            }
        }
    }
    found
}

impl SplitNumber {
    pub fn hits_by_text(&self, hits: &[Hit]) -> Vec<(usize, Hit)> {
        let (Some(first), Some(last)) = (self.places.first(), self.places.last()) else { return Vec::new() };
        let Some(whole) = hits.iter().find(|hit| hit.start < first.1 && last.0 < hit.end && NUMBER_ENTITIES.contains(&hit.entity.as_str())) else { return Vec::new() };
        self.fragments.iter().map(|fragment| (fragment.text, Hit { start: fragment.start, end: fragment.end, ..whole.clone() })).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined_texts(texts: &[&str]) -> Vec<String> {
        split_numbers(texts).into_iter().map(|split| split.joined).collect()
    }

    #[test]
    fn joins_a_number_cut_across_texts_and_around_a_short_reply() {
        assert_eq!(joined_texts(&["SSN 536-22", "-8814"]), vec!["SSN 536-22-8814"; 2]);
        assert_eq!(joined_texts(&["SSN 536-22", "go on", "8814, thanks"]), vec!["SSN 536-228814", "SSN 536-22-8814"]);
        assert_eq!(joined_texts(&["SSN 536", "22", "8814"]), vec!["SSN 536228814", "SSN 536-22-8814"]);
    }

    #[test]
    fn leaves_short_counts_and_parts_of_words_alone() {
        for texts in [vec!["take 2", "10 minutes"], vec!["build a4bf92", "123456789"], vec!["room 12", "see 536228814"], vec!["SSN 536-22", "I have 2 of them, go on", "8814"]] {
            assert_eq!(joined_texts(&texts), Vec::<String>::new(), "{texts:?}");
        }
    }

    #[test]
    fn a_number_found_in_the_whole_covers_each_piece() {
        let texts = vec!["SSN 536-22 ".to_string(), "-8814 ok".to_string()];
        let split = &split_numbers(&texts)[0];
        let hit = |entity: &str| Hit { start: 4, end: 15, entity: entity.to_string(), score: 0.9, detector: "x".to_string() };
        let pieces: Vec<&str> = split.hits_by_text(&[hit("US_SSN")]).iter().map(|(text, hit)| &texts[*text][hit.start..hit.end]).collect();
        assert_eq!(pieces, vec!["536-22", "-8814"]);
        assert!(split.hits_by_text(&[hit("DATE_TIME")]).is_empty());
    }
}
