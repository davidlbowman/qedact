use regex::{Flags, Regex, Span};

use crate::recognizer::{Pattern, Prerequisite, Recognizer};

const MONTH: &str = r"(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)";
const WEEKDAY: &str = r"(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun)";
const ISO_DATE_TIME: &str = r"\d{4}-\d{2}-\d{2}[Tt ]\d{2}:\d{2}(?::\d{2}(?:[.,]\d{1,9})?)?(?:[Zz]|[+-]\d{2}:?\d{2})?";
const EPOCH_SECONDS_OR_MILLISECONDS_SINCE_2017: &str = r"1[5-9]\d{11}|1[5-9]\d{8}";
const LEVEL: &str = r"TRACE|DEBUG|INFO|NOTICE|WARN|WARNING|ERROR|ERR|FATAL|CRITICAL|CRIT|SEVERE";
const PERSONAL_DATE_WORDS: &[&str] = &[
    "admit", "admission", "appointment", "appt", "birth", "born", "death", "deceased", "died", "discharg", "dob", "dod",
    "encounter", "procedure", "schedul", "seen", "servic", "surg", "visit",
];

const WORDS_AFTER_A_TIME_OF_CARE: &[&str] = &["admitted", "arrived", "assessed", "called", "discharged", "evaluated", "examined", "phoned", "presented", "seen", "visited"];

const MIDNIGHT_DATE_TIME: &str = r"\d{4}-\d{2}-\d{2}[Tt ]00:00(?::00(?:[.,]0{1,9})?)?(?:[Zz]|[+-]\d{2}:?\d{2})?(?![\d.,:])";

pub struct EventTimes {
    log_header: Regex,
    machine_timestamp: Regex,
    date_at_midnight: Regex,
}

fn machine_timestamp_shapes() -> String {
    let rfc_1123 = format!(r"{WEEKDAY}, \d{{2}} {MONTH} \d{{4}} \d{{2}}:\d{{2}}:\d{{2}} (?:GMT|UTC|[+-]\d{{4}})");
    let common_log = format!(r"\d{{2}}/{MONTH}/\d{{4}}:\d{{2}}:\d{{2}}:\d{{2}}(?: [+-]\d{{4}})?");
    let syslog = format!(r"{MONTH} [ \d]\d \d{{2}}:\d{{2}}:\d{{2}}");
    format!(r"{ISO_DATE_TIME}|{rfc_1123}|{common_log}|{syslog}|{EPOCH_SECONDS_OR_MILLISECONDS_SINCE_2017}")
}

impl EventTimes {
    pub fn new() -> EventTimes {
        let shapes = machine_timestamp_shapes();
        let syslog_source = r"(?:[ \t]+\S+[ \t]+[^\s\[\]:]+(?:\[\d+\])?:)?";
        let header_token = format!(r"\[?(?:(?:{shapes}){syslog_source}|{LEVEL})\]?");
        let flags = Flags { ignore_case: false, multi_line: true, dot_all: false };
        let compile = |pattern: &str| Regex::built_in_with_flags(pattern, flags);
        EventTimes {
            log_header: compile(&format!(r"^(?:{header_token}(?:[ \t]+|$))+")),
            machine_timestamp: compile(&format!(r"(?<![0-9A-Za-z_.:/-])(?:{shapes})(?![\w:])")),
            date_at_midnight: compile(MIDNIGHT_DATE_TIME),
        }
    }

    pub fn spans(&self, text: &str) -> Vec<Span> {
        let mut spans: Vec<Span> = self.log_header.find_all(text).into_iter().filter(|&span| !self.is_personal(text, span)).collect();
        for (start, end) in self.machine_timestamp.find_all(text) {
            if !follows_personal_date_word(&text[..start]) && !self.is_personal(text, (start, end)) {
                spans.push((start, end));
            }
        }
        spans
    }

    fn is_personal(&self, text: &str, span: Span) -> bool {
        self.holds_a_date_at_midnight(text, span) || precedes_a_word_of_care(&text[span.1..])
    }

    fn holds_a_date_at_midnight(&self, text: &str, (start, end): Span) -> bool {
        self.date_at_midnight.is_match(&text[start..end])
    }
}

fn precedes_a_word_of_care(after: &str) -> bool {
    let after = after.trim_start_matches(' ');
    let word = &after[..after.find(|character: char| !character.is_ascii_alphabetic()).unwrap_or(after.len())];
    WORDS_AFTER_A_TIME_OF_CARE.contains(&word)
}

fn follows_personal_date_word(before: &str) -> bool {
    let line = before.rsplit('\n').next().unwrap_or(before);
    let starts_with_stem = |word: &str, stem: &str| word.len() >= stem.len() && word.as_bytes()[..stem.len()].eq_ignore_ascii_case(stem.as_bytes());
    line.split(|character: char| !character.is_ascii_alphanumeric())
        .any(|word| PERSONAL_DATE_WORDS.iter().any(|&stem| starts_with_stem(word, stem)))
}

pub fn iso_date_times() -> Recognizer {
    Recognizer::unchecked(
        "IsoDateTimeRecognizer",
        "DATE_TIME",
        vec![Pattern::built_in(&format!(r"(?<![0-9A-Za-z_.:/-]){ISO_DATE_TIME}(?![\w:])"), 0.6, Prerequisite::AnyByte(b"-"))],
        &[],
    )
}

#[cfg(test)]
mod tests {
    use super::EventTimes;

    fn event_times(text: &str) -> Vec<&str> {
        EventTimes::new().spans(text).into_iter().map(|(start, end)| &text[start..end]).collect()
    }

    #[test]
    fn finds_the_timestamp_level_and_syslog_source_that_open_a_line() {
        assert_eq!(event_times("2025-10-09 14:52:18,352 INFO processing claim"), vec!["2025-10-09 14:52:18,352 INFO ", "2025-10-09 14:52:18,352"]);
        assert_eq!(event_times("Jan 12 00:54:43 worker-7 ehr-sync[62808]: booked"), vec!["Jan 12 00:54:43 worker-7 ehr-sync[62808]: ", "Jan 12 00:54:43"]);
        assert_eq!(event_times("event 2026-09-23t03:23:56.102z done"), vec!["2026-09-23t03:23:56.102z"]);
        assert_eq!(event_times("one\n1715576030444 INFO patient"), vec!["1715576030444 INFO ", "1715576030444"]);
    }

    #[test]
    fn finds_machine_timestamps_without_a_personal_date_nearby() {
        assert_eq!(event_times("Date: Fri, 28 Mar 2025 23:04:04 GMT"), vec!["Fri, 28 Mar 2025 23:04:04 GMT"]);
        assert_eq!(event_times(r#"[04/Jan/2025:09:28:49 +0000] "GET /healthz""#), vec!["[04/Jan/2025:09:28:49 +0000] ", "04/Jan/2025:09:28:49 +0000"]);
        assert_eq!(event_times("token issued_at=1735447615 expires_in=3600"), vec!["1735447615"]);
    }

    #[test]
    fn leaves_dates_of_care_and_birth_and_phone_numbers() {
        for text in [
            "Admitted 2026-11-18T00:00:00Z via ED",
            "DOB 2015-07-21T00:00:00Z",
            "your visit with Dr. Haugen is on 2023-12-14T08:30:00",
            "INSERT INTO appointments (patient_name, starts_at) VALUES ('Ann Lee', '2026-11-14T07:15:00')",
            "1984-10-06 is the date of birth",
            "call 4255550143",
            "EDD 2024-04-27T00:00:00Z",
            "2019-10-06 00:00:00",
            "2025-01-09 08:30 called by the patient",
            "admitted on 2025-03-19t00:00:00z",
            "Note\n2025-01-09T08:30:00 seen in clinic",
        ] {
            assert_eq!(event_times(text), Vec::<&str>::new(), "{text}");
        }
    }

    #[test]
    fn a_date_serialized_at_midnight_is_a_date_not_an_event_time() {
        let text = "[2025-07-03T23:15:32.219Z] [DEBUG] EDD 2024-05-22 00:00:00.000";
        assert_eq!(event_times(text), vec!["[2025-07-03T23:15:32.219Z] [DEBUG] ", "2025-07-03T23:15:32.219Z"]);
    }
}
