use regex::{Flags, Regex};

use crate::recognizer::{Check, Finder, Found, Pattern, Prerequisite, Recognizer};
use crate::text_facts::TextFacts;

const SECRET: &str = "SECRET";
const CASE_SENSITIVE: Flags = Flags { ignore_case: false, multi_line: true, dot_all: true };
const ISSUED_KEY_SCORE: f64 = 1.0;
const LABELLED_SCORE: f64 = 0.85;
const SHORTEST_PASSWORD: usize = 4;
const SHORTEST_PASSWORD_IN_A_SENTENCE: usize = 6;
const SHORTEST_KEY: usize = 8;
const SHORTEST_KEY_WITHOUT_DIGITS: usize = 16;
const SHORTEST_NUMERIC_KEY: usize = 6;
const LONGEST_SECRET: usize = 4096;
const LONGEST_LINK: usize = 120;
const PASSWORD_SYMBOLS: &str = "!@#$%^&*+=?~";

const ISSUED_KEYS: &[(&str, &[&str])] = &[
    (r"(?:AKIA|ASIA|ABIA|ACCA)[A-Z0-9]{16}", &["akia", "asia", "abia", "acca"]),
    (r"gh[pousr]_[A-Za-z0-9]{30,}", &["ghp_", "gho_", "ghu_", "ghs_", "ghr_"]),
    (r"github_pat_\w{22,}", &["github_pat_"]),
    (r"gl(?:pat|dt|rt|cbt|ptt|ft|soat|agent)-[\w-]{20,}", &["glpat-", "gldt-", "glrt-", "glcbt-", "glptt-", "glft-", "glsoat-", "glagent-"]),
    (r"xox[abeoprs]-[\w-]{10,}", &["xox"]),
    (r"xapp-\d-[\w-]{10,}", &["xapp-"]),
    (r"[sr]k_(?:live|test)_[A-Za-z0-9]{10,}", &["k_live_", "k_test_"]),
    (r"whsec_[A-Za-z0-9+/=]{20,}", &["whsec_"]),
    (r"sk-(?=[\w-]*\d)[\w-]{20,}", &["sk-"]),
    (r"AIza[\w-]{30,}", &["aiza"]),
    (r"ya29\.[\w-]{20,}", &["ya29."]),
    (r"GOCSPX-[\w-]{20,}", &["gocspx-"]),
    (r"SG\.[\w-]{16,}\.[\w-]{16,}", &["sg."]),
    (r"SK[0-9a-f]{32}", &["sk"]),
    (r"npm_[A-Za-z0-9]{30,}", &["npm_"]),
    (r"pypi-[\w-]{30,}", &["pypi-"]),
    (r"dckr_pat_[\w-]{20,}", &["dckr_pat_"]),
    (r"hf_[A-Za-z0-9]{30,}", &["hf_"]),
    (r"gsk_[A-Za-z0-9]{40,}", &["gsk_"]),
    (r"xai-[A-Za-z0-9]{40,}", &["xai-"]),
    (r"nvapi-[\w-]{40,}", &["nvapi-"]),
    (r"do[opr]_v1_[0-9a-f]{40,}", &["_v1_"]),
    (r"shp(?:at|ca|pa|ss)_[0-9A-Fa-f]{32}", &["shpat_", "shpca_", "shppa_", "shpss_"]),
    (r"sq0(?:atp|csp)-[\w-]{20,}", &["sq0"]),
    (r"dapi[0-9a-f]{32}", &["dapi"]),
    (r"hv[sb]\.[\w-]{20,}", &["hvs.", "hvb."]),
    (r"key-[0-9a-f]{32}", &["key-"]),
    (r"lin_api_[A-Za-z0-9]{30,}", &["lin_api_"]),
    (r"\d{8,10}:AA[\w-]{32,}", &[":aa"]),
    (r"AGE-SECRET-KEY-1[0-9A-Z]{50,}", &["age-secret-key-"]),
];

const PASSWORD_LABEL: &str = "pass(?:word|wd|phrase|code)|pwd";
const KEY_LABEL: &str = concat!(
    "(?:api|secret|access|account|private|signing|encryption|master|auth|session|service|license)[ _-]{0,2}(?:access[ _-]?)?key",
    "|client[ _-]?secret|secret|token|credential"
);
const COMMANDS_TAKING_A_PASSWORD: &[(&str, &str, &str)] = &[
    ("mysql", r"mysql(?:dump|admin|import|show)?", r"-p(?=\S)"),
    ("mariadb", r"mariadb(?:-[a-z]+)?", r"-p(?=\S)"),
    ("redis-cli", "redis-cli", r"(?:-a|--pass)[ =]+"),
    ("sshpass", "sshpass", r"-p ?"),
    ("mongo", r"mongo(?:sh|dump|restore|export|import)?", r"-p[ =]+"),
    ("docker", "docker login", r"-p[ =]+"),
    ("podman", "podman login", r"-p[ =]+"),
    ("curl", "curl", r#"(?:-u|--user|--proxy-user)[ =]*["']?[^\s:"']{1,80}:"#),
    ("openssl", r"openssl [a-z0-9]+", r"(?:-k +|-pass(?:in|out)? pass:)"),
    ("ldap", r"ldap(?:search|modify|add|delete|passwd|whoami)", r"-w +"),
    ("unzip", "unzip", r"-P ?"),
    ("7z", "7z[ar]?", r"-p(?=\S)"),
];
const PLACEHOLDERS: &[&str] = &[
    "admin", "bearer", "changeme", "correct", "disabled", "empty", "enabled", "example", "expired", "false", "hidden", "incorrect", "invalid", "masked", "missing",
    "none", "null", "optional", "pass", "password", "password123", "redacted", "required", "reset", "secret", "string", "text", "token", "true", "undefined",
    "unknown", "valid", "your_password", "your-password", "yourpassword",
];

fn case_sensitive(regex: &str, score: f64, prerequisite: Prerequisite) -> Pattern {
    Pattern { regex: Regex::built_in_with_flags(regex, CASE_SENSITIVE), score, prerequisite }
}

pub fn issued_key() -> Recognizer {
    let patterns = ISSUED_KEYS
        .iter()
        .map(|(shape, prefixes)| case_sensitive(&format!(r"(?<![A-Za-z0-9]){shape}(?![A-Za-z0-9])"), ISSUED_KEY_SCORE, Prerequisite::AnyWord(prefixes)))
        .collect();
    Recognizer::unchecked("IssuedKeyRecognizer", SECRET, patterns, &[])
}

pub fn private_key() -> Recognizer {
    let boundary = |side: &str| format!(r"-----{side} (?:[A-Z0-9]+ ){{0,3}}PRIVATE KEY(?: BLOCK)?-----");
    let (begin, end) = (boundary("BEGIN"), boundary("END"));
    let key_text = r"(?:[A-Za-z0-9+/=]|\s|\\[nr])*";
    let mentions_one = Prerequisite::AnyWord(&["private key"]);
    let patterns = vec![
        case_sensitive(&format!(r"{begin}(?:(?!-----)[\s\S])*{end}"), ISSUED_KEY_SCORE, mentions_one),
        case_sensitive(&format!(r"{begin}{key_text}[A-Za-z0-9+/=]"), ISSUED_KEY_SCORE, mentions_one),
    ];
    Recognizer::unchecked("PrivateKeyRecognizer", SECRET, patterns, &[])
}

pub fn web_token() -> Recognizer {
    let token = r"(?<![A-Za-z0-9])eyJ[\w-]{8,}\.[\w-]{8,}(?:\.[\w-]*)?";
    Recognizer::unchecked("WebTokenRecognizer", SECRET, vec![case_sensitive(token, ISSUED_KEY_SCORE, Prerequisite::AnyWord(&["eyj"]))], &[])
}

pub fn authorization_header() -> Recognizer {
    let mentions_one = Prerequisite::AnyWord(&["bearer", "basic", "authorization"]);
    let patterns = vec![
        Pattern::built_in(r"(?<=\bbearer )(?=[\w.~+/=-]*\d)[\w.~+/=-]{12,}", LABELLED_SCORE, mentions_one),
        Pattern::built_in(r"(?<=\bauthorization: basic )[A-Za-z0-9+/]{6,}={0,2}", LABELLED_SCORE, mentions_one),
    ];
    Recognizer::unchecked("AuthorizationHeaderRecognizer", SECRET, patterns, &[])
}

pub fn login_in_url() -> Recognizer {
    let login = Pattern::built_in(r#"(?<=://)[^\s/:@"'<>]*:[^\s/"'<>]+(?=@[\w\[])"#, 0.95, Prerequisite::AnyWord(&["://"]));
    Recognizer::new("UrlLoginRecognizer", SECRET, vec![login], &[], Check::DropIfInvalid(has_no_real_password))
}

fn has_no_real_password(login: &str) -> bool {
    login.split_once(':').is_none_or(|(_, password)| stands_for_a_secret(password))
}

pub fn stands_for_a_secret(value: &str) -> bool {
    let is_mask = value.chars().all(|character| matches!(character, '*' | 'x' | 'X' | '#' | '-' | '.' | '?' | '_' | '•'));
    let is_variable_name = |name: &str| !name.is_empty() && name.chars().all(|character| character.is_ascii_uppercase() || character == '_');
    let is_expression = value.starts_with(['<', '{', '[', '(']) || value.starts_with("${") || value.starts_with("$(") || value.starts_with("%(") || value.contains("env.") || value.contains("environ");
    is_mask || is_expression || (value.contains('_') && is_variable_name(value)) || value.strip_prefix('$').is_some_and(is_variable_name) || PLACEHOLDERS.iter().any(|placeholder| placeholder.eq_ignore_ascii_case(value))
}

#[derive(Clone, Copy, PartialEq)]
enum Link {
    Assigned,
    Told,
    ToldLater,
    Adjacent,
}

struct Label {
    words: &'static [&'static str],
    regex: Regex,
    accepts: fn(&str, Link, bool) -> bool,
}

struct Command {
    word: &'static str,
    option: Regex,
}

pub struct LabelledSecretFinder {
    commands: Vec<Command>,
    labels: Vec<Label>,
    assignment: Regex,
    sentence: Regex,
    longer_sentence: Regex,
}

pub fn labelled_secret() -> Recognizer {
    Recognizer::with_finder("LabelledSecretRecognizer", SECRET, &[], Finder::LabelledSecret(LabelledSecretFinder::new()))
}

impl LabelledSecretFinder {
    fn new() -> LabelledSecretFinder {
        let label = |words, shapes: &str, accepts| Label { words, regex: Regex::built_in(&format!(r"(?i)(?:{shapes})(?![A-Za-z])")), accepts };
        let command = |&(word, name, option): &(&'static str, &str, &str)| Command { word, option: Regex::built_in(&format!(r"\b(?:{name})\b(?: [^\n|;]{{0,200}}?)? {option}")) };
        LabelledSecretFinder {
            commands: COMMANDS_TAKING_A_PASSWORD.iter().map(command).collect(),
            labels: vec![label(&["pass", "pwd"], PASSWORD_LABEL, is_password as fn(&str, Link, bool) -> bool), label(&["key", "secret", "token", "credential"], KEY_LABEL, is_key)],
            assignment: Regex::built_in(r#"(?i)^(?:_{1,2}(?:hash|value))?(?:\\?["'`*]|\*\*){0,3}(?:</t[hd]>\s*<td>|(?: [a-z]+="[a-z]*")?>|\s{0,40}(?::=|=>|[:=|])(?:\*\*)?\s{0,40}(?:- )?)"#),
            sentence: Regex::built_in(r#"(?i)^["'`*)]{0,3},?\s(?:which |that )?(?:(?:(?:for|of) [\w@.-]+ )?(?:is|was|are|were|will be|would be|could be|should not be|should be|set to|changed to|reset to|hashed as|named|called)(?: now)?:?\s)"#),
            longer_sentence: Regex::built_in(r#"(?i)^(?:,? [\w@./-]+){0,7}?,? (?:used to be|is|was|be|to|to be|such as|to use|will use)\s"#),
        }
    }

    pub fn find(&self, text: &str, facts: &TextFacts) -> Vec<Found> {
        let mut found = Vec::new();
        for label in self.labels.iter().filter(|label| label.words.iter().any(|word| facts.contains_word(word))) {
            for (_, label_end) in label.regex.find_all(text) {
                if let Some((start, end)) = self.value_after(text, label_end, label.accepts) {
                    found.push(Found { start, end, score: LABELLED_SCORE });
                }
            }
        }
        for command in self.commands.iter().filter(|command| facts.contains_word(command.word)) {
            for (_, option_end) in command.option.find_all(text) {
                let (start, end, _) = value_at(text, option_end);
                let value = &text[start..end];
                if !value.is_empty() && !value.starts_with('-') && !stands_for_a_secret(value) {
                    found.push(Found { start, end, score: LABELLED_SCORE });
                }
            }
        }
        found
    }

    fn link_end(&self, link: Link, rest: &str) -> Option<usize> {
        let matched = |regex: &Regex| regex.find_at(rest, 0).map(|(_, end)| end);
        match link {
            Link::Assigned => matched(&self.assignment),
            Link::Told => matched(&self.sentence),
            Link::Adjacent => {
                let gap = rest.strip_prefix(',').unwrap_or(rest);
                gap.starts_with(' ').then(|| rest.len() - gap.len() + 1)
            }
            Link::ToldLater => matched(&self.longer_sentence),
        }
    }

    fn value_after(&self, text: &str, label_end: usize, accepts: fn(&str, Link, bool) -> bool) -> Option<(usize, usize)> {
        let near = near_text(text, label_end, LONGEST_LINK);
        [Link::Assigned, Link::Told, Link::Adjacent, Link::ToldLater].into_iter().find_map(|link| {
            let link_end = self.link_end(link, near)?;
            let (start, end, is_quoted) = value_at(text, label_end + link_end);
            let value = &text[start..end];
            let is_accepted = !value.is_empty() && !stands_for_a_secret(value) && accepts(value, link, is_quoted);
            is_accepted.then_some((start, end))
        })
    }
}

fn value_at(text: &str, position: usize) -> (usize, usize, bool) {
    let rest = &text[position..];
    let opening = rest.len() - rest.trim_start_matches(['*', '`', '\\']).len();
    let quote = rest[opening..].chars().next().filter(|character| matches!(character, '"' | '\''));
    let start = position + opening + quote.map_or(0, char::len_utf8);
    let near = near_text(text, start, LONGEST_SECRET);
    let length = quote.and_then(|quote| quoted_length(near, quote)).unwrap_or_else(|| unquoted_length(near));
    (start, start + length, quote.is_some())
}

fn near_text(text: &str, start: usize, longest: usize) -> &str {
    let mut end = text.len().min(start + longest);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[start..end]
}

fn quoted_length(rest: &str, quote: char) -> Option<usize> {
    let length = rest.find([quote, '\n'])?;
    rest[length..].starts_with(quote).then(|| rest[..length].trim_end_matches('\\').len())
}

fn starts_another_parameter(rest: &str) -> bool {
    let Some(rest) = rest.strip_prefix('&') else { return false };
    let after_name = rest.trim_start_matches(|character: char| character.is_ascii_alphanumeric() || "_-.".contains(character));
    after_name.len() < rest.len() && after_name.starts_with('=')
}

fn unquoted_length(rest: &str) -> usize {
    let ends_value = |at: usize, character: char| character.is_whitespace() || "\"'`<>|,;\\".contains(character) || starts_another_parameter(&rest[at..]);
    let length = rest.char_indices().find(|&(at, character)| ends_value(at, character)).map_or(rest.len(), |(at, _)| at);
    let mut value = &rest[..length];
    loop {
        let has_an_unopened_bracket = |close: char, open: char| value.ends_with(close) && !value.contains(open);
        let is_open = has_an_unopened_bracket(')', '(') || has_an_unopened_bracket(']', '[') || has_an_unopened_bracket('}', '{');
        if !is_open && !value.ends_with(['.', ':', '?']) && !value.ends_with("**") {
            return value.len();
        }
        value = &value[..value.len() - 1];
    }
}

fn has_digit(value: &str) -> bool {
    value.chars().any(|character| character.is_ascii_digit())
}

fn has_letter(value: &str) -> bool {
    value.chars().any(char::is_alphabetic)
}

fn has_symbol(value: &str) -> bool {
    value.contains(|character| PASSWORD_SYMBOLS.contains(character))
}

fn has_capital_inside(value: &str) -> bool {
    has_letter(value) && value.chars().skip(1).any(char::is_uppercase) && value.chars().any(char::is_lowercase)
}

fn is_password(value: &str, link: Link, is_quoted: bool) -> bool {
    let looks_chosen = has_digit(value) || has_symbol(value);
    match link {
        Link::Assigned if is_quoted => value.len() >= SHORTEST_PASSWORD && !value.contains(' '),
        Link::Assigned => value.len() >= SHORTEST_PASSWORD && (looks_chosen || has_capital_inside(value)),
        Link::Told | Link::Adjacent if is_quoted => value.len() >= SHORTEST_PASSWORD && !value.contains(' ') && (looks_chosen || has_capital_inside(value)),
        Link::Told => value.len() >= SHORTEST_PASSWORD_IN_A_SENTENCE && looks_chosen,
        Link::ToldLater => value.len() >= SHORTEST_KEY && has_digit(value) && has_letter(value) && (has_symbol(value) || has_capital_inside(value)) || value.len() >= SHORTEST_KEY && has_capital_inside(value) && has_symbol(value),
        Link::Adjacent => value.len() >= SHORTEST_PASSWORD_IN_A_SENTENCE && looks_chosen && has_letter(value) && !value.contains(['=', '/']),
    }
}

fn is_key(value: &str, link: Link, _: bool) -> bool {
    let is_key_text = value.chars().all(|character| character.is_ascii_alphanumeric() || "_-.+/=~:".contains(character)) && !value.contains("://");
    let is_mixed = value.len() >= SHORTEST_KEY && has_digit(value) && has_letter(value);
    let is_long = value.len() >= SHORTEST_KEY_WITHOUT_DIGITS && has_capital_inside(value) && !value.contains('.');
    let is_number = link == Link::Assigned && value.len() >= SHORTEST_NUMERIC_KEY && value.chars().all(|character| character.is_ascii_digit());
    let is_told_enough = link != Link::ToldLater || (is_mixed && value.len() >= SHORTEST_KEY_WITHOUT_DIGITS);
    is_key_text && is_told_enough && (is_mixed || is_long || is_number)
}

#[cfg(test)]
mod tests {
    use crate::Recognizers;

    fn secrets<'text>(recognizers: &Recognizers, text: &'text str) -> Vec<&'text str> {
        recognizers.scan(text).into_iter().filter(|hit| hit.entity == "SECRET").map(|hit| &text[hit.start..hit.end]).collect()
    }

    fn assert_found(recognizers: &Recognizers, text: &str, secret: &str) {
        assert!(secrets(recognizers, text).contains(&secret), "{text}: {:?}", secrets(recognizers, text));
    }

    #[test]
    fn keys_are_known_by_what_their_issuer_starts_them_with() {
        let recognizers = Recognizers::new();
        for (prefix, body) in [
            ("AKIA", "Q3EGRIZSOMEX7T2B"),
            ("ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8"),
            ("sk-ant-", "api03-Zk3vT9qLw7Rb2Xc8Nd5Fh1"),
            ("sk_live_", "4eC39HqLyjWDarjtT1zdp7dc"),
            ("xoxb-", "2718281828-abcDEF123ghi"),
            ("glpat-", "x7Yk2Lm9Qp4Rt6Wv8Zb3"),
        ] {
            let key = format!("{prefix}{body}");
            assert_found(&recognizers, &format!("rotate {key}, please"), &key);
            assert_found(&recognizers, &format!("url?k={key}&x=1"), &key);
        }
        assert_eq!(secrets(&recognizers, "the disk-usage-report-for-2026-12 task, sk-learn and AKIA"), Vec::<&str>::new());
    }

    #[test]
    fn a_password_is_found_after_its_label() {
        let recognizers = Recognizers::new();
        for (text, password) in [
            ("Password: Harbor!42x", "Harbor!42x"),
            ("**Password:** Harbor!42x\n", "Harbor!42x"),
            ("| Password   | Harbor42@ |", "Harbor42@"),
            (r#"{"db_password": "letmein", "x": 1}"#, "letmein"),
            (r#"{\"password\": \"tai2Hoi4ap\"}"#, "tai2Hoi4ap"),
            ("PGPASSWORD=hunter22 psql", "hunter22"),
            ("<keyPassword type=\"str\">Quu3aiB6</keyPassword>", "Quu3aiB6"),
            ("<th>key__password</th><td>Quu3aiB6</td>", "Quu3aiB6"),
            ("my password is Harbor!42x.", "Harbor!42x"),
            ("the new password Harbor@2023, then", "Harbor@2023"),
            ("The password provided by the user is Z9$rLkP5mW@8. You", "Z9$rLkP5mW@8"),
            ("a strong password, such as Garden$Path$2023, for", "Garden$Path$2023"),
            ("--password=2R7nw&p7 --set", "2R7nw&p7"),
            ("?password=2R7nwp7&page=2", "2R7nwp7"),
            ("password hashed as 'I8h_mdihaq&'.", "I8h_mdihaq&"),
        ] {
            assert_found(&recognizers, text, password);
        }
    }

    #[test]
    fn a_password_is_found_after_the_option_that_carries_it() {
        let recognizers = Recognizers::new();
        for (text, password) in [
            ("mysql -h db -u app -pgrapevine orders", "grapevine"),
            ("redis-cli -h cache -a grapevine info", "grapevine"),
            ("sshpass -p 'two words' ssh ops@host", "two words"),
            ("curl -s -u svc:grapevine https://host/health", "grapevine"),
            ("curl --user 'svc:grapevine' https://host/health", "grapevine"),
            ("docker login host -u ci -p grapevine", "grapevine"),
            ("openssl rsa -in key.pem -passin pass:grapevine", "grapevine"),
            ("unzip -P grapevine archive.zip", "grapevine"),
        ] {
            assert_found(&recognizers, text, password);
        }
        for text in [
            "mysql -h db -u app -p orders",
            "mysql -P 3306 -h db",
            "mongosh -p --host db",
            "docker run -p 8080:80 web",
            "curl -u \"$USER:$PASS\" https://host",
            "curl -s https://host:8080/a",
            "redis-cli -a \"$REDIS_PASSWORD\" info",
            "unzip -p archive.zip notes.txt",
        ] {
            assert_eq!(secrets(&recognizers, text), Vec::<&str>::new(), "{text}");
        }
    }

    #[test]
    fn a_key_is_found_after_its_label() {
        let recognizers = Recognizers::new();
        for (text, key) in [
            ("api_key=K9mWb8rTj2yZv7xP", "K9mWb8rTj2yZv7xP"),
            ("the api key: K9mWb8rTj2yZv7xP, to", "K9mWb8rTj2yZv7xP"),
            ("Your API key, which is d1b2f5e9-6a7c-4e3f-8b2d-9c1e0a2f3b4c.", "d1b2f5e9-6a7c-4e3f-8b2d-9c1e0a2f3b4c"),
            ("aws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCY", "wJalrXUtnFEMI/K7MDENG/bPxRfiCY"),
            ("Authorization: Bearer 9f8e7d6c5b4a39281706", "9f8e7d6c5b4a39281706"),
            ("API Key:**\n- api_dev_7rT5jQWp0sGh8bLz\n", "api_dev_7rT5jQWp0sGh8bLz"),
            ("I set the client secret to 6183cf4ebcb1ef8b298709ee but", "6183cf4ebcb1ef8b298709ee"),
            ("an issue with the API key api_prod_A9LzW4tZ3rX6 was reported", "api_prod_A9LzW4tZ3rX6"),
            ("clientSecret: 'Zx81kLmQpRtv'", "Zx81kLmQpRtv"),
        ] {
            assert_found(&recognizers, text, key);
        }
    }

    #[test]
    fn a_login_in_a_url_and_a_private_key_are_covered_whole() {
        let recognizers = Recognizers::new();
        assert_found(&recognizers, "postgresql://app:Va@Put5#38@db.internal:5432/clinic", "app:Va@Put5#38");
        assert_found(&recognizers, "redis://:hunter22@cache:6379", ":hunter22");
        let private_key = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow==\nabc\n-----END RSA PRIVATE KEY-----";
        assert_found(&recognizers, &format!("key:\n{private_key}\nthanks"), private_key);
        assert_found(&recognizers, "k -----BEGIN PRIVATE KEY-----\\nMIIEow", "-----BEGIN PRIVATE KEY-----\\nMIIEow");
    }

    #[test]
    fn talk_about_secrets_is_not_a_secret() {
        let recognizers = Recognizers::new();
        for text in [
            "password reset for 3 users, password: required, password=None",
            "wrong password 3 times; the password is incorrect",
            "the password must be 8-16 characters and the token limit for gpt-4o-mini is 128k-tokens",
            "the token service moved to us-east-1a and key rotation is due 2026-12-24T10:00:00Z",
            "token expired, max_tokens=4096, token count: 512, token_type: bearer",
            "api_key = os.environ['API_KEY'], password=${DB_PASSWORD}, secret: <your-secret>, token=$TOKEN",
            "commit 9f8e7d6c5b4a392817069f8e7d6c5b4a39281706 and sha256:9f8e7d6c5b4a39281706",
            "postgres://user:password@localhost and postgres://app:****@db and http://host:8080/a@b",
            "the secret to good soup; an API key rotation; private key exchange",
            "const token = await getToken(); let password = config.db.password;",
        ] {
            assert_eq!(secrets(&recognizers, text), Vec::<&str>::new(), "{text}");
        }
    }
}
