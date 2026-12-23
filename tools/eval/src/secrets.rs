use random::SplitMix64;

use crate::chat_secrets;
use crate::labeled_text::{labeled, plain, Segment};
use crate::templates::Category;

const DIGITS: &str = "0123456789";
const HEX: &str = "0123456789abcdef";
const LETTERS_AND_DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const CAPITALS_AND_DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const BASE64: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const GENERATED_PASSWORD: &str = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%^&*";
const WORDS: &[&str] = &["Tulip", "Walrus", "Copper", "Marble", "Pepper", "Violin", "Saffron", "Glacier", "Bramble", "Lantern", "Pickle", "Comet"];
const KEY_LINES: std::ops::Range<usize> = 3..9;

pub const CATEGORIES: &[Category] = &[
    Category { name: "secret_prompt", weight: 25, log_header_percent: 0, templates: PROMPTS },
    Category { name: "secret_config", weight: 25, log_header_percent: 0, templates: CONFIGURATION },
    Category { name: "secret_log", weight: 20, log_header_percent: 40, templates: LOGS },
    Category { name: "neg_secret_talk", weight: 30, log_header_percent: 0, templates: TALK },
];

const PROMPTS: &[&str] = &[
    "Why do I get a 401? I'm calling the API with ‹secret_issued› and it worked yesterday.",
    "here's my key ‹secret_issued› can you write a script that lists every ‹svc› bucket",
    "The wifi password is ‹secret_password› and the guest network has none. Make a sign for the lobby.",
    "Can you help me reset the VPN? username ‹user›, password ‹secret_password›",
    "Draft an onboarding email. Their temporary password will be ‹secret_password› until they change it.",
    "I pasted my .env, what's wrong with it?\n\nPORT=‹port›\nAPI_KEY=‹secret_opaque›\nDEBUG=true",
    "is this private key valid?\n\n‹secret_pem›",
    "Decode this for me: ‹secret_jwt›",
    "Convert this to Python:\n\ncurl -H \"Authorization: Bearer ‹secret_opaque›\" https://api.example.com/v1/‹svc›",
    "This connection string times out, why? postgresql://‹svc›:‹secret_login›",
    "My password for the portal used to be ‹secret_password›, is that strong enough?",
    "rotate the token please, the old one was ‹secret_issued›",
    "Log in as the test user with the passphrase ‹secret_password› and tell me what you see.",
    "I set the client secret to ‹secret_opaque› but the OAuth flow fails.",
    "Translate to Spanish: Your new password: ‹secret_password›. Do not share it.",
    "The staging key (‹secret_issued›) leaked, what should I do first?",
];

const CONFIGURATION: &[&str] = &[
    "database:\n  host: db.internal\n  port: ‹port›\n  password: ‹secret_password›\n",
    r#"{"service": "‹svc›", "api_key": "‹secret_opaque›", "retries": 3}"#,
    r#"{"username": "‹svc›", "password": "‹secret_password›"}"#,
    "[default]\naws_access_key_id = ‹secret_aws_id›\naws_secret_access_key = ‹secret_aws›\nregion = ‹region›",
    "export GITHUB_TOKEN=‹secret_issued›\nexport REGION=‹region›",
    "const client = new Client({ apiKey: '‹secret_opaque›', timeout: ‹ms› });",
    "spring.datasource.password=‹secret_password›\nspring.datasource.driver=org.postgresql.Driver",
    "tls:\n  key: |\n‹secret_pem›\n",
    "DATABASE_URL=mysql://‹svc›:‹secret_login›",
    "variable \"db_password\" {\n  default = \"‹secret_password›\"\n}",
    "<add key=\"ClientSecret\" value=\"x\" /><password>‹secret_password›</password>",
    "machine api.example.com login ‹svc› password ‹secret_password›",
    "ENV STRIPE_KEY ‹secret_issued›",
    "headers = {\"X-Auth-Token\": \"‹secret_opaque›\"}",
    "helm upgrade ‹svc› . --set auth.password=‹secret_password› --set replicas=3",
    "signing_key: \"‹secret_opaque›\"\nttl: ‹ms›",
];

const LOGS: &[&str] = &[
    "login failed user=‹svc› password=‹secret_password› status=‹status›",
    "‹method› ‹route›?access_token=‹secret_opaque›&page=2 ‹status› ‹ms›ms",
    "outgoing request headers: {Authorization=Bearer ‹secret_opaque›, Accept=*/*}",
    "connecting to amqp://‹svc›:‹secret_login›",
    "‹svc› rejected key ‹secret_issued›: revoked",
    "token refreshed: ‹secret_jwt› expires_in=3600",
    "config loaded {\"region\":\"‹region›\",\"clientSecret\":\"‹secret_opaque›\"}",
    "retrying with credentials AccessKey=‹secret_aws_id› region=‹region›",
    "env dump: HOME=/root REDIS_PASSWORD=‹secret_password› LANG=C",
    "Invalid API key provided: ‹secret_issued›. Check your dashboard.",
    "session_token=‹secret_opaque› issued for tenant ‹tenant›",
    "exec: mysql -h db --password=‹secret_password› -e 'select 1'",
];

const TALK: &[&str] = &[
    "password reset requested for ‹n› accounts, ‹ms›ms",
    "the password is incorrect or the account is locked",
    "How long should a password be, and should it expire every ‹n› days?",
    "token expired after ‹ms› ms, refreshing",
    "usage: {\"prompt_tokens\": ‹n›, \"completion_tokens\": ‹ms›, \"total_tokens\": 48210}",
    "api_key = os.environ[\"SERVICE_API_KEY\"]",
    "password: ${DB_PASSWORD}\ntoken: <your-token>",
    "merged ‹neg_sha› into main, image sha256:‹neg_digest›",
    "Explain how public key cryptography protects a session key.",
    "primary key (tenant_id, created_at), foreign key visits.id",
    "secret/‹svc›-tls mounted at /etc/tls, 2 keys",
    "‹svc› request ‹uuid› finished in ‹ms›ms",
    "x-ratelimit-remaining-tokens: 149984",
    "Write a function that checks whether a password has a digit and a symbol.",
    "let token = lexer.next_token(); if token.kind == Kind::Number { count += 1 }",
    "etag \"‹neg_sha›\" matched, cache key page:‹route›:‹n›",
    "KeyError: 'password' at line ‹n›, no secret named ‹svc›-db in namespace default",
    "GET https://example.com:8443/@handle/posts ‹status›",
    "The secret ingredient is ‹n› grams of butter.",
    "wrong passcode 3 times, wait ‹n› minutes",
];

fn characters(random: &mut SplitMix64, alphabet: &str, count: usize) -> String {
    let alphabet = alphabet.as_bytes();
    (0..count).map(|_| alphabet[random.below(alphabet.len() as u64) as usize] as char).collect()
}

fn issued(random: &mut SplitMix64, format: usize) -> String {
    match format {
        0 => format!("ghp_{}", characters(random, LETTERS_AND_DIGITS, 36)),
        1 => format!("sk-proj-{}", characters(random, LETTERS_AND_DIGITS, 48)),
        2 => format!("sk_live_{}", characters(random, LETTERS_AND_DIGITS, 24)),
        3 => format!("xoxb-{}-{}-{}", characters(random, DIGITS, 12), characters(random, DIGITS, 12), characters(random, LETTERS_AND_DIGITS, 24)),
        4 => format!("AIza{}", characters(random, LETTERS_AND_DIGITS, 35)),
        5 => format!("glpat-{}", characters(random, LETTERS_AND_DIGITS, 20)),
        6 => format!("npm_{}", characters(random, LETTERS_AND_DIGITS, 36)),
        7 => format!("SG.{}.{}", characters(random, LETTERS_AND_DIGITS, 22), characters(random, LETTERS_AND_DIGITS, 43)),
        8 => format!("sk-ant-api03-{}", characters(random, LETTERS_AND_DIGITS, 60)),
        9 => format!("hf_{}", characters(random, LETTERS_AND_DIGITS, 34)),
        10 => format!("dop_v1_{}", characters(random, HEX, 64)),
        _ => format!("github_pat_{}_{}", characters(random, LETTERS_AND_DIGITS, 22), characters(random, LETTERS_AND_DIGITS, 59)),
    }
}

pub const ISSUED_FORMATS: usize = 12;
pub const PASSWORD_FORMATS: usize = 8;

fn password(random: &mut SplitMix64, format: usize) -> String {
    let word = random.pick(WORDS).to_string();
    let other = random.pick(WORDS).to_string();
    match format {
        0 => format!("{word}{}!", random.between(10, 9999)),
        1 => format!("{word}@{}", random.between(1950, 2026)),
        2 => characters(random, GENERATED_PASSWORD, 14) + "7",
        3 => format!("{word}{other}{}", random.between(1, 99)),
        4 => format!("{}-{}-{}", word.to_lowercase(), other.to_lowercase(), random.between(10, 99)),
        5 => format!("{}{}", word.to_lowercase(), random.between(100, 999)),
        6 => format!("{}$${other}", random.between(10, 99)),
        _ => word.replace('a', "@").replace('e', "3").replace('l', "1") + "#9",
    }
}

fn private_key(random: &mut SplitMix64) -> String {
    let kind = random.pick(&["", "RSA ", "EC ", "OPENSSH "]).to_string();
    let lines = random.between(KEY_LINES.start as u64, KEY_LINES.end as u64);
    let body: Vec<String> = (0..lines).map(|_| characters(random, BASE64, 64)).collect();
    format!("-----BEGIN {kind}PRIVATE KEY-----\n{}\n-----END {kind}PRIVATE KEY-----", body.join("\n"))
}

pub fn segments(slot: &str, random: &mut SplitMix64, mut pick_format: impl FnMut(&mut SplitMix64, usize) -> usize) -> Option<Vec<Segment>> {
    let value = match slot {
        "secret_issued" => {
            let format = pick_format(random, ISSUED_FORMATS);
            issued(random, format)
        }
        "secret_password" | "secret_login" => {
            let format = pick_format(random, PASSWORD_FORMATS);
            password(random, format)
        }
        "secret_opaque" if random.percent_chance(30) => characters(random, HEX, 39) + "7",
        "secret_opaque" => characters(random, LETTERS_AND_DIGITS, 31) + "4",
        "secret_aws_id" => format!("AKIA{}", characters(random, CAPITALS_AND_DIGITS, 16)),
        "secret_aws" => characters(random, BASE64, 39) + "5",
        "secret_jwt" => format!("eyJ{}.eyJ{}.{}", characters(random, LETTERS_AND_DIGITS, 33), characters(random, LETTERS_AND_DIGITS, 90), characters(random, LETTERS_AND_DIGITS, 43)),
        "secret_pem" => private_key(random),
        "neg_sha" => return Some(vec![plain(&characters(random, HEX, 40))]),
        "neg_digest" => return Some(vec![plain(&characters(random, HEX, 64))]),
        other => match chat_secrets::lookalike(other, random) {
            Some(text) => return Some(vec![plain(&text)]),
            None => chat_secrets::value(other, random, pick_format)?,
        },
    };
    let host = (slot == "secret_login").then(|| plain("@db.internal:5432/clinic"));
    Some([labeled(&value, "SECRET")].into_iter().chain(host).collect())
}
