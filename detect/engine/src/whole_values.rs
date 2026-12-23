use hits::Hit;
use regex::{Regex, Span};
use std::collections::HashMap;

const FEWEST_DIGITS_OF_A_PARTIAL_IDENTIFIER: usize = 2;
const NOT_IDENTIFIERS: &[&str] = &["PERSON", "LOCATION", "DATE_TIME", "IP_ADDRESS", "URL", "EMAIL_ADDRESS", "ORGANIZATION", "MISC"];
const HYPHENATED_IDENTIFIER: &str = r"(?<![\w./-])(?=[0-9-]*[A-Z])(?:[A-Z0-9]{1,16}-){1,7}[A-Z0-9]{1,16}(?![\w-]|/\w)";
const SPACED_DIGIT_GROUPS: &str = r"(?<![\w./:-])(?:[A-Z]{1,4}[ -]?)?\d{2,6}(?: \d{2,6}){2,7}(?: [A-Z]{1,2})?(?![\w-]|[./:]\d)";
const PHONE_WITH_EXTENSION: &str = r"(?<![\w.-])(?:\+?\d{1,3}[ .-])?(?:\(\d{2,4}\) ?|\d{2,4}[ .-])\d{3,4}[ .-]\d{3,4}(?: ?x\d{1,5})?(?![\w-])";
const WEEKDAY_BEFORE_A_DATE: &str = r"\b(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun)(?:[a-z]{0,3}day)?,? (?:[A-Z][a-z]{2,8} \d{1,2}|\d{1,2} [A-Z][a-z]{2,8})\b";
const USERNAME: &str = r"(?<![\w./@\\-])[A-Za-z]+\d*(?:_[A-Za-z0-9]+)*(?![\w/\\(-]|\.\w)";
const DOUBLE_SURNAME: &str = r"(?<![\w-])[A-ZÀ-ÖØ-Þ][a-zß-öø-ÿ]+(?:-[A-ZÀ-ÖØ-Þ][a-zß-öø-ÿ]+)+(?![\w-])";
const NUMBERED_STREET: &str = r"(?<![\w.:/-])(?:No\.? ?)?(?!(?:19|20)\d\d )\d{1,6}[A-Z]?(?:/\d{1,5})? [A-ZÀ-ÖØ-Þ][A-ZÀ-ÖØ-Þa-zß-öø-ÿ'.-]+(?: [A-ZÀ-ÖØ-Þa-zß-öø-ÿ'.-]+){0,3}(?=[,*|;<\r\n]|$)";
const STREET_THEN_NUMBER: &str = r"[A-ZÀ-ÖØ-Þ][A-ZÀ-ÖØ-Þa-zß-öø-ÿ'.-]+(?: [A-ZÀ-ÖØ-Þa-zß-öø-ÿ'.-]+){0,3},? (?:No[.:] ?)?\d{1,4}[A-Za-z]?(?=[,*|;<\r\n]|$)";

pub struct WholeValues {
    identifiers: Vec<Regex>,
    dates: Vec<Regex>,
    people: Vec<Regex>,
    places: Vec<Regex>,
}

impl WholeValues {
    pub fn new() -> WholeValues {
        let compile = |shapes: &[&str]| shapes.iter().map(|shape| Regex::built_in(shape)).collect();
        WholeValues {
            identifiers: compile(&[HYPHENATED_IDENTIFIER, SPACED_DIGIT_GROUPS, PHONE_WITH_EXTENSION]),
            dates: compile(&[WEEKDAY_BEFORE_A_DATE]),
            people: compile(&[USERNAME, DOUBLE_SURNAME]),
            places: compile(&[NUMBERED_STREET, STREET_THEN_NUMBER]),
        }
    }

    fn shapes_of(&self, text: &str, hit: &Hit) -> &[Regex] {
        match hit.entity.as_str() {
            "DATE_TIME" => &self.dates,
            "PERSON" => &self.people,
            "LOCATION" => &self.places,
            entity if NOT_IDENTIFIERS.contains(&entity) => &[],
            _ if text[hit.start..hit.end].bytes().filter(u8::is_ascii_digit).count() < FEWEST_DIGITS_OF_A_PARTIAL_IDENTIFIER => &[],
            _ => &self.identifiers,
        }
    }

    pub fn widen(&self, text: &str, hits: Vec<Hit>) -> Vec<Hit> {
        let mut spans_by_shape: HashMap<*const Regex, Vec<Span>> = HashMap::new();
        let mut whole = |hit: Hit| {
            let (mut start, mut end) = (hit.start, hit.end);
            for shape in self.shapes_of(text, &hit) {
                let spans = spans_by_shape.entry(shape as *const Regex).or_insert_with(|| shape.find_all(text));
                let first = spans.partition_point(|&(_, span_end)| span_end <= hit.start);
                for &(span_start, span_end) in spans[first..].iter().take_while(|&&(span_start, _)| span_start < hit.end) {
                    start = start.min(span_start);
                    end = end.max(span_end);
                }
            }
            Hit { start, end, ..hit }
        };
        hits.into_iter().map(&mut whole).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widened<'a>(text: &'a str, found: &str, entity: &str) -> &'a str {
        let start = text.find(found).unwrap();
        let hit = Hit { start, end: start + found.len(), entity: entity.to_string(), score: 0.9, detector: "model".to_string() };
        let whole = WholeValues::new().widen(text, vec![hit]).remove(0);
        &text[whole.start..whole.end]
    }

    #[test]
    fn a_hit_on_part_of_a_value_takes_all_of_it() {
        for (text, found, entity, whole) in [
            ("plan A279-4K5-ZL91 ok", "A279", "ID", "A279-4K5-ZL91"),
            ("ticket IT-2023-001.", "2023", "ID", "IT-2023-001"),
            ("acct 8456 372 105 KL, ok", "8456 372 105", "PHONE_NUMBER", "8456 372 105 KL"),
            ("call (578) 793-6931 x847 now", "793-6931", "PHONE_NUMBER", "(578) 793-6931 x847"),
            ("on Saturday, November 09, 2013", "November 09, 2013", "DATE_TIME", "Saturday, November 09, 2013"),
            ("user laura_630 left", "laura", "PERSON", "laura_630"),
            ("as told by tw_ada449.", "ada449", "PERSON", "tw_ada449"),
            ("by Ada Okafor-Reyes today", "Ada Okafor", "PERSON", "Ada Okafor-Reyes"),
            ("ship to 391 Brown Access, Toddbury", "Brown Access", "LOCATION", "391 Brown Access"),
            ("at Rua das Flores, 88", "Flores", "LOCATION", "Rua das Flores, 88"),
        ] {
            assert_eq!(widened(text, found, entity), whole, "{text}");
        }
    }

    #[test]
    fn neighbours_that_are_not_part_of_the_value_stay() {
        for (text, found, entity) in [
            ("room 12 Ada Okafor", "Ada Okafor", "PERSON"),
            ("in 2024 Boston, again", "Boston", "LOCATION"),
            ("okafor_labs.csv", "okafor", "PERSON"),
            ("export_okafor(2)", "okafor", "PERSON"),
            ("code 4821 at 09:15", "4821", "ID"),
            ("536-22-8814-48213977", "536-22-8814", "US_SSN"),
            ("k8s-ab12 node", "12", "ID"),
        ] {
            assert_eq!(widened(text, found, entity), found, "{text}");
        }
    }
}
