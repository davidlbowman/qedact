use hits::Hit;
use patterns::stands_for_a_secret;
use regex::Regex;
use strict::is_uuid;

const LONGEST_DIGIT_RUN_IN_A_MACHINE_NAME: usize = 4;
const FEWEST_DIGITS_OF_AN_IDENTIFIER: usize = 7;
const SHORTEST_SECRET: usize = 3;
const SHORTEST_HASH: usize = 7;
const HOME_FOLDERS: &[&str] = &["home/", "Users/", "users/"];
const CLOUD_REGION: &str = r"^(?:us|eu|ap|ca|sa|me|af|il|mx|cn|uk|asia|europe|northamerica|southamerica|australia)(?:-gov|-iso[a-z]?)?-(?:north|south|east|west|central){1,2}(?:-?\d[a-z]?|-[a-z]+)?$";
const TIME_ZONE: &str = r"^(?:Africa|America|Antarctica|Asia|Atlantic|Australia|Europe|Indian|Pacific)/[A-Z][A-Za-z_/+-]*$";
const QUALIFIED_CLASS: &str = r"^(?:[a-z][a-z0-9_]*\.){2,}[A-Z$][A-Za-z0-9_$.]*$";
const WORKLOAD_REPLICA: &str = r"^[a-z][a-z0-9-]*-[0-9a-f]{8,10}-[0-9a-z]{5}$";
const AMPERSAND_ABBREVIATION: &str = r"^[A-Z](?:&[A-Z])+$";
const DECIMAL: &str = r"^\d+\.\d+$";

fn run_around<'a>(text: &'a str, start: usize, end: usize, belongs: &dyn Fn(char) -> bool) -> &'a str {
    let before: usize = text[..start].chars().rev().take_while(|&character| belongs(character)).map(char::len_utf8).sum();
    let after: usize = text[end..].chars().take_while(|&character| belongs(character)).map(char::len_utf8).sum();
    &text[start - before..end + after]
}

fn is_word_joined_by(marks: &'static str) -> impl Fn(char) -> bool {
    move |character| character.is_ascii_alphanumeric() || marks.contains(character)
}

fn is_minor_part_of_a_word(text: &str, hit: &Hit) -> bool {
    let guessed = &text[hit.start..hit.end];
    guessed.chars().all(char::is_alphabetic) && guessed.len() * 2 <= run_around(text, hit.start, hit.end, &char::is_alphabetic).len()
}

fn is_hash(word: &str) -> bool {
    let has = |belongs: fn(&u8) -> bool| word.bytes().any(|byte| belongs(&byte));
    word.len() >= SHORTEST_HASH && word.bytes().all(|byte| byte.is_ascii_hexdigit()) && has(u8::is_ascii_digit) && has(u8::is_ascii_alphabetic)
}

pub struct MachineShapes {
    cloud_region: Regex,
    time_zone: Regex,
    qualified_class: Regex,
    workload_replica: Regex,
    ampersand_abbreviation: Regex,
    decimal: Regex,
}

impl MachineShapes {
    pub fn new() -> MachineShapes {
        MachineShapes {
            cloud_region: Regex::built_in(CLOUD_REGION),
            time_zone: Regex::built_in(TIME_ZONE),
            qualified_class: Regex::built_in(QUALIFIED_CLASS),
            workload_replica: Regex::built_in(WORKLOAD_REPLICA),
            ampersand_abbreviation: Regex::built_in(AMPERSAND_ABBREVIATION),
            decimal: Regex::built_in(DECIMAL),
        }
    }

    pub fn explain(&self, text: &str, hit: &Hit) -> bool {
        let guessed = &text[hit.start..hit.end];
        let run = |marks| run_around(text, hit.start, hit.end, &is_word_joined_by(marks));
        let hyphenated = run("-");
        if !guessed.chars().any(char::is_alphanumeric) || is_uuid(hyphenated.as_bytes()) || self.cloud_region.is_match(hyphenated) {
            return true;
        }
        match hit.entity.as_str() {
            "PERSON" | "LOCATION" => {
                is_minor_part_of_a_word(text, hit)
                    || self.time_zone.is_match(run("_/+-"))
                    || self.qualified_class.is_match(run("_$."))
                    || self.workload_replica.is_match(hyphenated)
                    || self.ampersand_abbreviation.is_match(run("&"))
            }
            "SECRET" => guessed.len() < SHORTEST_SECRET || is_hash(run("")) || stands_for_a_secret(run("_-.*$")) || stands_for_a_secret(guessed),
            "DATE_TIME" => guessed.contains("://") || self.decimal.is_match(guessed),
            _ => false,
        }
    }
}

pub fn is_titlecase(part: &str) -> bool {
    part.starts_with(|first: char| first.is_uppercase()) && part.chars().skip(1).all(char::is_lowercase)
}

fn could_be_a_written_name(word: &str) -> bool {
    word.split(['_', '-', '+']).all(is_titlecase)
}

fn could_hold_an_identifier(word: &str) -> bool {
    let longest_run = word.split(|character: char| !character.is_ascii_digit()).map(str::len).max().unwrap_or(0);
    longest_run > LONGEST_DIGIT_RUN_IN_A_MACHINE_NAME || word.chars().filter(char::is_ascii_digit).count() >= FEWEST_DIGITS_OF_AN_IDENTIFIER
}

fn follows_a_home_folder(text: &str, start: usize) -> bool {
    HOME_FOLDERS.iter().any(|folder| text[..start].ends_with(folder))
}

pub fn is_part_of_a_name(text: &str, hit: &Hit) -> bool {
    if !matches!(hit.entity.as_str(), "PERSON" | "LOCATION") || text[hit.start..hit.end].contains(char::is_whitespace) {
        return false;
    }
    let word = run_around(text, hit.start, hit.end, &|character| !character.is_whitespace());
    let is_joined = word.trim_matches(|mark: char| !mark.is_alphanumeric()).contains(|mark: char| "_./:-".contains(mark));
    let is_only_word = word.len() == text.trim().len();
    let is_called = word.starts_with('(') && word.ends_with(')') && text.contains(['/', '.']);
    (is_only_word || is_joined || is_called)
        && word.chars().all(|character| character.is_ascii_alphanumeric() || "_-./:(){}<>[]*$\\".contains(character))
        && !could_be_a_written_name(word.trim_matches(['(', ')']))
        && !could_hold_an_identifier(word)
        && !follows_a_home_folder(text, hit.start)
}

pub fn with_whole_numbers(text: &str, hit: Hit) -> Hit {
    let bytes = text.as_bytes();
    let is_digit_at = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let (mut start, mut end) = (hit.start, hit.end);
    if is_digit_at(start) {
        start -= bytes[..start].iter().rev().take_while(|byte| byte.is_ascii_digit()).count();
    }
    if end > start && is_digit_at(end - 1) {
        end += bytes[end..].iter().take_while(|byte| byte.is_ascii_digit()).count();
    }
    Hit { start, end, ..hit }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guess(text: &str, guessed: &str, entity: &str) -> Hit {
        let start = text.find(guessed).unwrap();
        Hit { start, end: start + guessed.len(), entity: entity.to_string(), score: 0.9, detector: "model".to_string() }
    }

    #[test]
    fn shapes_only_machines_write_explain_a_guess() {
        let shapes = MachineShapes::new();
        for (text, guessed, entity) in [
            ("moved to us-west-2 today", "us", "LOCATION"),
            ("build on ap-southeast-2", "ap-southeast-2", "DATE_TIME"),
            ("zone America/New_York set", "New", "PERSON"),
            ("at com.example.ehr.PatientMerger", "com.example.ehr", "LOCATION"),
            ("pod intake-048e130b87-b8ae9 up", "intake", "LOCATION"),
            ("caller asked for omeprazole", "om", "PERSON"),
            ("Here is the H&P", "H&P", "PERSON"),
            ("a `quoted` word", "`", "PERSON"),
            ("amount 2043.83", "2043.83", "DATE_TIME"),
            ("token = os.environ[name]", "environ", "SECRET"),
            ("read from BILLING_API_KEY", "BILLING_API_KEY", "SECRET"),
            ("mysql -p", "-p", "SECRET"),
            ("revert 9f8e7d6 please", "9f8e7d6", "SECRET"),
            ("etag 0d8f47968ed646c0a928e8cd2ca960ae", "8ed646c0a928", "SECRET"),
            ("id 0d8f4796-8ed6-46c0-a928-e8cd2ca960ae", "8ed6", "DATE_TIME"),
        ] {
            assert!(shapes.explain(text, &guess(text, guessed, entity)), "{text}");
        }
        for (text, guessed, entity) in [
            ("seen by Ada Okafor", "Ada Okafor", "PERSON"),
            ("login jokafor7 ok", "okafor", "PERSON"),
            ("moved to Portland", "Portland", "LOCATION"),
            ("born 04.12.1961", "04.12.1961", "DATE_TIME"),
            ("mail ada.okafor", "ada", "PERSON"),
            ("the gate wants 4417", "4417", "SECRET"),
            ("the bank sent 88120467", "88120467", "SECRET"),
            ("wifi is grapevine", "grapevine", "SECRET"),
        ] {
            assert!(!shapes.explain(text, &guess(text, guessed, entity)), "{text}");
        }
    }

    #[test]
    fn names_of_code_are_told_from_people_named_in_the_same_place() {
        for (text, guessed) in [
            ("check_eligibility", "eligibility"),
            ("clinic/billing/eligibility.py:203 (check_eligibility)", "eligibility"),
            ("clinic/billing/eligibility.py:203 (reserve)", "reserve"),
            ("austin", "austin"),
            ("/api/v1/patients/{id}", "patients"),
            ("com.example.SlotService.reserve", "SlotService"),
        ] {
            assert!(is_part_of_a_name(text, &guess(text, guessed, "PERSON")), "{text}");
        }
        for (text, guessed) in [
            ("Ada Okafor", "Ada Okafor"),
            ("Ada Okafor", "Okafor"),
            ("ada okafor", "okafor"),
            ("Okafor", "Okafor"),
            ("Ada_Okafor", "Ada_Okafor"),
            ("/home/aokafor/app/labs.py", "aokafor"),
            ("export_48213977", "export_48213977"),
            ("/search?last=okafor", "okafor"),
        ] {
            assert!(!is_part_of_a_name(text, &guess(text, guessed, "PERSON")), "{text}");
        }
        assert!(!is_part_of_a_name("check_eligibility", &guess("check_eligibility", "check", "US_SSN")));
    }

    #[test]
    fn a_guess_inside_a_number_covers_all_of_it() {
        let text = "chart (8373814) ok";
        let whole = with_whole_numbers(text, guess(text, "3814", "DATE_TIME"));
        assert_eq!(&text[whole.start..whole.end], "8373814");
    }
}
