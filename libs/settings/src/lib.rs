use std::str::FromStr;
use std::time::Duration;

const OFF: &str = "off";
const FALSE_WORDS: [&str; 4] = ["0", "false", "no", "off"];

pub fn text(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.trim().is_empty())
}

pub fn text_or(name: &str, default: &str) -> String {
    text(name).unwrap_or_else(|| default.to_string())
}

fn is_off(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case(OFF)
}

pub fn text_or_off(name: &str) -> Option<String> {
    text(name).filter(|value| !is_off(value))
}

pub fn switch(name: &str) -> bool {
    text(name).is_some_and(|value| !FALSE_WORDS.contains(&value.trim().to_ascii_lowercase().as_str()))
}

pub fn number<Number: FromStr>(name: &str, default: Number) -> Result<Number, String> {
    match text(name) {
        None => Ok(default),
        Some(value) => value.trim().parse().map_err(|_| format!("{name} must be a number, not {value}")),
    }
}

pub fn mebibytes(name: &str, default: usize) -> Result<usize, String> {
    number(name, default).map(|mebibytes| mebibytes << 20)
}

pub fn seconds_or_off(name: &str, default: Option<Duration>) -> Result<Option<Duration>, String> {
    let Some(value) = text(name) else {
        return Ok(default);
    };
    if is_off(&value) {
        return Ok(None);
    }
    parse_seconds(&value).map(Some).ok_or_else(|| format!("{name} must be a number of seconds or {OFF}, not {value}"))
}

pub fn seconds(name: &str, default: Duration) -> Result<Duration, String> {
    match text(name) {
        None => Ok(default),
        Some(value) => parse_seconds(&value).ok_or_else(|| format!("{name} must be a number of seconds, not {value}")),
    }
}

fn parse_seconds(value: &str) -> Option<Duration> {
    let seconds: f64 = value.trim().trim_end_matches('s').parse().ok()?;
    (seconds.is_finite() && seconds >= 0.0).then(|| Duration::try_from_secs_f64(seconds).ok()).flatten()
}

pub fn pair(first: &str, second: &str) -> Result<Option<(String, String)>, String> {
    match (text(first), text(second)) {
        (None, None) => Ok(None),
        (Some(one), Some(other)) => Ok(Some((one, other))),
        _ => Err(format!("{first} and {second} go together")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_seconds_as_whole_or_decimal_numbers_with_an_optional_unit() {
        assert_eq!(parse_seconds("15"), Some(Duration::from_secs(15)));
        assert_eq!(parse_seconds("0.5s"), Some(Duration::from_millis(500)));
        assert_eq!(parse_seconds("-1"), None);
        assert_eq!(parse_seconds("soon"), None);
    }

    #[test]
    fn reads_off_in_any_case_and_with_spaces_around_it() {
        for off in ["off", "OFF", " Off "] {
            assert!(is_off(off), "{off}");
        }
        for value in ["0.0.0.0:4318", "offline", "of"] {
            assert!(!is_off(value), "{value}");
        }
    }

    #[test]
    fn unset_settings_take_their_defaults() {
        let unset = "SETTINGS_TEST_NEVER_SET";
        assert_eq!(text(unset), None);
        assert_eq!(text_or(unset, "fallback"), "fallback");
        assert_eq!(text_or_off(unset), None);
        assert!(!switch(unset));
        assert_eq!(mebibytes(unset, 2), Ok(2 << 20));
        assert_eq!(number(unset, 7usize), Ok(7));
        assert_eq!(seconds(unset, Duration::from_secs(3)), Ok(Duration::from_secs(3)));
        assert_eq!(seconds_or_off(unset, None), Ok(None));
        assert_eq!(pair(unset, "SETTINGS_TEST_ALSO_NEVER_SET"), Ok(None));
    }
}
