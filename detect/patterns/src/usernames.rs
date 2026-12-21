use crate::recognizer::{Check, Pattern, Prerequisite, Recognizer};

const SHARED_ACCOUNTS: &[&str] = &[
    "admin", "administrator", "all", "anonymous", "apache", "app", "appuser", "build", "builder", "centos", "channel",
    "daemon", "debian", "default", "ec2-user", "everyone", "git", "guest", "here", "jenkins", "mysql", "nginx", "node",
    "nobody", "postgres", "public", "redis", "root", "runner", "service", "shared", "system", "test", "ubuntu", "user",
    "users", "www-data",
];

pub fn is_shared_account(name: &str) -> bool {
    let name = name.trim_start_matches('@');
    SHARED_ACCOUNTS.iter().any(|shared| shared.eq_ignore_ascii_case(name))
}

fn is_shared_account_or_host_name(name: &str) -> bool {
    let looks_like_host_name = name.contains('.') && !name.contains(' ');
    is_shared_account(name) || looks_like_host_name
}

fn recognizer(name: &'static str, patterns: Vec<Pattern>, is_not_a_person: fn(&str) -> bool) -> Recognizer {
    Recognizer { name, entity: "PERSON", patterns, context_words: &[], check: Check::DropIfInvalid(is_not_a_person) }
}

pub fn usernames() -> Recognizer {
    recognizer(
        "UsernameRecognizer",
        vec![
            Pattern::new(r"(?<=(?-i:/home/|/Users/|\\Users\\))[A-Za-z0-9._-]{2,64}", 0.6, Prerequisite::AnyWord(&["home/", "users"])),
            Pattern::new(r"(?<=\buid=)[^,+=\s]{2,64}", 0.6, Prerequisite::AnyWord(&["uid="])),
            Pattern::new(r"(?:^|(?<=\s))@[A-Za-z][A-Za-z0-9_.-]{0,38}[A-Za-z0-9_](?=\s|$|[,;!?](?:\s|$))", 0.6, Prerequisite::AnyByte(b"@")),
        ],
        is_shared_account,
    )
}

pub fn directory_common_names() -> Recognizer {
    recognizer(
        "DirectoryCommonNameRecognizer",
        vec![Pattern::new(r"(?<=\bcn=)[^,+=\n]{2,64}", 0.6, Prerequisite::AnyWord(&["cn="]))],
        is_shared_account_or_host_name,
    )
}
