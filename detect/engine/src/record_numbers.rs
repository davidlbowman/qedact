use hits::Hit;

const FEWEST_DIGITS_OF_A_RECORD_NUMBER: usize = 5;
const LONGEST_RECORD_NUMBER: usize = 14;
const MOST_PREFIX_LETTERS: usize = 3;
const SCORE_AFTER_A_NAME: f64 = 0.6;
const DETECTOR: &str = "NumberAfterName";

fn is_record_number(value: &str) -> bool {
    let digits = value.chars().filter(char::is_ascii_digit).count();
    let letters = value.chars().filter(char::is_ascii_uppercase).count();
    let hyphens = value.chars().filter(|&character| character == '-').count();
    digits >= FEWEST_DIGITS_OF_A_RECORD_NUMBER
        && letters <= MOST_PREFIX_LETTERS
        && hyphens <= 1
        && digits + letters + hyphens == value.len()
        && value.len() <= LONGEST_RECORD_NUMBER
        && value.ends_with(|last: char| last.is_ascii_digit())
}

pub fn numbers_after_names(text: &str, hits: &[Hit]) -> Vec<Hit> {
    let number_after = |name: &Hit| {
        let after = &text[name.end..];
        let start = name.end + after.len() - after.trim_start_matches(' ').strip_prefix('(')?.len();
        let value = text[start..].split_once(')')?.0;
        is_record_number(value).then(|| Hit {
            start,
            end: start + value.len(),
            entity: "MEDICAL_RECORD_NUMBER".to_string(),
            score: SCORE_AFTER_A_NAME,
            detector: DETECTOR.to_string(),
        })
    };
    hits.iter().filter(|hit| hit.entity == "PERSON").filter_map(number_after).collect()
}

pub fn with_prefix_letters(text: &str, hit: Hit) -> Hit {
    let digits = text[hit.start..].bytes().take_while(u8::is_ascii_digit).count();
    let before = &text[..hit.start];
    let outside = before.trim_end_matches(|character: char| character.is_ascii_uppercase());
    let letters = before.len() - outside.len();
    if digits < FEWEST_DIGITS_OF_A_RECORD_NUMBER || letters > MOST_PREFIX_LETTERS || outside.ends_with(char::is_alphanumeric) {
        return hit;
    }
    Hit { start: hit.start - letters, ..hit }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(text: &str, value: &str, entity: &str) -> Hit {
        let start = text.find(value).unwrap();
        Hit { start, end: start + value.len(), entity: entity.to_string(), score: 0.9, detector: "model".to_string() }
    }

    fn numbers(text: &str) -> Vec<&str> {
        numbers_after_names(text, &[hit(text, "Ada Okafor", "PERSON")]).into_iter().map(|found| &text[found.start..found.end]).collect()
    }

    #[test]
    fn a_number_in_parentheses_after_a_name_is_a_record_number() {
        assert_eq!(numbers("Progress note for Ada Okafor (PT6759877):"), ["PT6759877"]);
        assert_eq!(numbers("Ada Okafor (28229023) and more (99887766)"), ["28229023"]);
        assert_eq!(numbers("Ada Okafor(R98-34912)"), ["R98-34912"]);
    }

    #[test]
    fn other_things_in_parentheses_are_left_alone() {
        for text in ["Ada Okafor (she/her)", "Ada Okafor (2 visits)", "Ada Okafor (2026)", "Ada Okafor (2026-12-22)", "Ada Okafor wrote (28229023)", "Ada Okafor (28229023", "Ada Okafor"] {
            assert!(numbers(text).is_empty(), "{text}");
        }
        let text = "Seattle (28229023)";
        assert!(numbers_after_names(text, &[hit(text, "Seattle", "LOCATION")]).is_empty());
    }

    #[test]
    fn a_hit_on_the_digits_takes_the_letters_before_them() {
        let widened = |text: &str, value: &str| {
            let found = with_prefix_letters(text, hit(text, value, "MEDICAL_RECORD_NUMBER"));
            text[found.start..found.end].to_string()
        };
        assert_eq!(widened("E1798870", "1798870"), "E1798870");
        assert_eq!(widened("seen PT4327788 today", "4327788"), "PT4327788");
        assert_eq!(widened("ORDER4327788", "4327788"), "4327788");
        assert_eq!(widened("xE4327788", "4327788"), "4327788");
        assert_eq!(widened("Q3 2026", "2026"), "2026");
    }
}
