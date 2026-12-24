use random::SplitMix64;

use crate::templates::Category;

pub(crate) const DIGITS: &str = "0123456789";
const UPPER_HEX: &str = "0123456789ABCDEF";
pub(crate) const LETTERS_AND_DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
pub(crate) const BASE64: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const RECOVERY_CHARACTERS: &str = "abcdefghjkmnpqrstuvwxyz23456789";

const WORDS: &[&str] = &[
    "anchor", "basket", "candle", "desert", "engine", "falcon", "garden", "hammer", "island", "jungle", "kettle", "ladder", "magnet", "needle", "orange",
    "paddle", "quartz", "ribbon", "saddle", "timber", "umbrella", "velvet", "window", "yellow", "zipper", "biscuit", "canyon", "dolphin", "feather", "gravel",
    "harvest", "iceberg", "jacket", "kitten", "lemonade", "mustard", "noodle", "octopus", "pumpkin", "rocket", "sandwich", "thunder", "violet", "waffle",
];

pub const PIN_FORMATS: usize = 6;
pub const ONE_TIME_CODE_FORMATS: usize = 6;
pub const PASSPHRASE_FORMATS: usize = 5;
pub const CHOSEN_PASSWORD_FORMATS: usize = 8;
pub const RECOVERY_CODE_FORMATS: usize = 4;

pub const CATEGORIES: &[Category] = &[
    Category { name: "secret_code", weight: 22, log_header_percent: 0, templates: CODES },
    Category { name: "secret_phrase", weight: 14, log_header_percent: 0, templates: PASSPHRASES },
    Category { name: "secret_chat", weight: 22, log_header_percent: 0, templates: SHARED_LOGINS },
    Category { name: "secret_command", weight: 14, log_header_percent: 10, templates: COMMANDS },
    Category { name: "neg_code_talk", weight: 28, log_header_percent: 0, templates: HARMLESS },
];

pub const LOOKALIKE_CATEGORIES: &[Category] = &[Category { name: "neg_lookalike", weight: 1, log_header_percent: 10, templates: LOOKALIKES }];

const CODES: &[&str] = &[
    "the gate code is ‹secret_pin›, park on the left",
    "door code ‹secret_pin› then up the stairs",
    "Your verification code is ‹secret_otp›. It expires in ten minutes.",
    "use ‹secret_otp› to finish signing in",
    "my card pin is ‹secret_pin›, can you grab forty from the machine",
    "Alarm: ‹secret_pin›. You have thirty seconds after the beep.",
    "lockbox on the railing, combo ‹secret_pin›",
    "key safe ‹secret_pin› (slide the cover down first)",
    "just punch in ‹secret_pin› at the keypad and it buzzes",
    "Dial-in 212-555-0142, access code ‹secret_long_pin›#, host pin ‹secret_pin›",
    "phone passcode's ‹secret_pin› if you need the maps",
    "got the text yet? yes, it says ‹secret_otp›",
    "backup codes:\n‹secret_recovery›\n‹secret_recovery›\n‹secret_recovery›",
    "reset code: ‹secret_recovery›",
    "voicemail pin changed, now ‹secret_pin›",
    "SIM PUK ‹secret_long_pin›, don't get it wrong ten times",
    "locker 14, combination ‹secret_pin›",
    "the garage one is ‹secret_pin› and the back door is ‹secret_pin›",
    "pin? ‹secret_pin›",
    "tablet unlocks with ‹secret_pin›",
    "Enter ‹secret_otp› on the login page. We will never call you to ask for it.",
    "the code to get in after hours: ‹secret_pin› *",
    "2FA code for the bank just came through, ‹secret_otp›",
    "Bluetooth pairing key ‹secret_bytes›",
];

const PASSPHRASES: &[&str] = &[
    "wifi is ‹secret_phrase›, all lowercase",
    "Network: Guest-5G\nPassword: ‹secret_phrase›",
    "the passphrase for the backup drive is \"‹secret_phrase›\"",
    "I set the admin login to ‹secret_phrase› for now",
    "disk unlock phrase - ‹secret_phrase›",
    "when it prompts you type ‹secret_phrase› and hit enter",
    "ssh key passphrase: ‹secret_phrase›",
    "it's ‹secret_phrase› with no spaces at the end, for the wifi",
    "router password is on the sticker, it reads ‹secret_phrase›",
    "guest wifi key: ‹secret_phrase›",
    "Try the old one, ‹secret_phrase›, it might open the vault.",
    "the shared vault opens with ‹secret_phrase›",
];

const SHARED_LOGINS: &[&str] = &[
    "netflix pw is ‹secret_chosen› btw",
    "login ‹user› / ‹secret_chosen›",
    "try ‹secret_chosen› or ‹secret_chosen›, one of those works",
    "pasword ‹secret_chosen› dont tell ‹first›",
    "it should be ‹secret_chosen› unless ‹first› changed it",
    "creds for staging: ‹user›:‹secret_chosen›",
    "u: ‹user› p: ‹secret_chosen›",
    "Hi ‹first›, I reset your account. Sign in with ‹secret_chosen› and pick a new one.",
    "ok so username is ‹user› and the pass is ‹secret_chosen› capital first letter",
    "whats the hulu login? ‹user› and ‹secret_chosen›",
    "the pw got changed to ‹secret_chosen› after the breach",
    "my usual, ‹secret_chosen›, doesn't work anymore",
    "ftp box: user ‹user›, pwd ‹secret_chosen›, port 21",
    "Temporary login\nUser: ‹user›\nPass: ‹secret_chosen›",
    "I keep typing ‹secret_chosen› and it says wrong password",
    "she uses ‹secret_chosen› for everything, please make her stop",
    "new pass = ‹secret_chosen›",
    "can you log into the printer? admin and ‹secret_chosen›",
    "I'll use ‹secret_chosen› as the password unless you object",
    "Support reset it for me: ‹secret_chosen›",
];

const COMMANDS: &[&str] = &[
    "mysqldump -u root -p‹secret_chosen› clinic > dump.sql",
    "curl -u ‹user›:‹secret_chosen› https://api.example.com/v2/jobs",
    "sshpass -p '‹secret_chosen›' scp build.tar deploy@10.0.4.8:/srv",
    "CREATE ROLE reporting LOGIN PASSWORD '‹secret_chosen›';",
    "ALTER USER billing WITH ENCRYPTED PASSWORD '‹secret_chosen›';",
    "GRANT ALL ON clinic.* TO 'app'@'%' IDENTIFIED BY '‹secret_chosen›';",
    "htpasswd -b .htpasswd ‹user› ‹secret_chosen›",
    "network={\n  ssid=\"Clinic\"\n  psk=\"‹secret_phrase›\"\n}",
    "echo ‹secret_chosen› | sudo -S systemctl restart nginx",
    "docker login -u ‹user› -p ‹secret_chosen› registry.example.com",
    "redis-cli -a ‹secret_chosen› ping",
    "zip -P ‹secret_chosen› records.zip *.csv",
    "wifi.begin(\"Clinic\", \"‹secret_phrase›\");",
    "net use Z: \\\\files\\share ‹secret_chosen› /user:‹user›",
    "rar a -hp‹secret_chosen› dump.rar visits.csv",
    "| ‹user› | ‹secret_chosen› | active |",
];

const HARMLESS: &[&str] = &[
    "error code ‹n› means the disk is full",
    "Use promo code SUMMER at checkout for ten percent off.",
    "exit code 137 again, probably out of memory",
    "the area code changed from 312 to 773",
    "code review at 4, bring the diff",
    "zip code lookups take ‹ms› ms now",
    "What makes a passphrase strong? Four random words or more?",
    "Room 4417 is booked until ‹n› tomorrow",
    "order 88213 shipped, box 3 of 5",
    "pin the map to the wall next to the door",
    "the door is open, come in",
    "GPIO pin 17 goes low when the button is pressed",
    "I forgot my password again, how do I reset it?",
    "never share your verification code with anyone",
    "Enter the six digit code we sent to your phone.",
    "HTTP 401 means the login failed and 403 means it is not allowed",
    "two passwords are better than one, says nobody",
    "The combination of ‹n› and 12 gives the same total.",
    "the gate opens at 7 and closes at 22",
    "he ran 1500 meters in 4 12",
    "Set the alarm for 6 30 and wake me",
    "the wifi in the lobby is slow, ‹ms› ms to the gateway",
    "guest wifi is free, ask at the desk for the password",
    "add ‹n› to the total and divide by 4",
    "the yellow umbrella by the window is mine",
    "Buy a hammer, a ladder and some orange paint.",
    "mysqldump -u root -p clinic > dump.sql",
    "curl -u \"$USER:$PASS\" https://api.example.com/v2/jobs",
    "ssh -p 2222 deploy@10.0.4.8",
    "docker run -p 8080:80 nginx",
    "ALTER USER billing WITH PASSWORD NULL;",
    "mkdir -p build/release && cp -r dist build",
    "key signature of D major, two sharps",
    "the key takeaway is that revenue grew 14 percent",
    "Unlock level 12 by collecting ‹n› coins.",
    "login page redesign, ticket ‹n›",
    "user limit 25, pass rate 98 percent",
    "she passed the bar in 2019",
    "ICD code ‹n› and billing code 99213 on the same claim",
    "Python 3 12 broke the build, pin it to 3 11",
];

const LOOKALIKES: &[&str] = &[
    "git checkout ‹commit›",
    "bisect points at ‹commit›, that was Tuesday's merge",
    "HEAD is now at ‹sha› bump the changelog",
    "Merge branch 'main' (‹commit›) into release",
    "image: registry.example.com/web@sha256:‹sha256›",
    "pulled digest ‹sha256› in ‹ms› ms",
    "md5sum of the tarball is ‹hex›",
    "‹sha256›  release.tar.gz",
    "expected checksum ‹hex›, got ‹hex›",
    "\"integrity\": \"sha512-‹base64_digest›\",",
    "ETag: W/\"‹hex›\"",
    "If-None-Match: \"‹random_id›\"",
    "x-amz-request-id: ‹random_id›",
    "cf-ray: ‹hex8›‹hex8›-FRA",
    "correlation ‹uuid› took ‹ms› ms",
    "idempotency key ‹uuid› was already used",
    "trace_id=‹hex› span_id=‹hex8›‹hex8›",
    "document id ‹random_id› not found in the index",
    "s3://builds/‹random_id›/output.zip uploaded",
    "video id ‹random_id› has no captions",
    "cache key pages:‹hex› evicted",
    "main.‹hex8›.js 214 kB",
    "public key fingerprint is SHA256:‹base64_digest›",
    "certificate serial ‹hex› expires in 20 days",
    "ssh-ed25519 ‹base64_digest› laptop",
    "container ‹sha256› exited with 0",
    "volume pvc-‹uuid› bound",
    "nonce ‹random_id› reused, request dropped",
    "go.sum: github.com/x/y v1.4.0 h1:‹base64_digest›=",
    "background: #‹hex_color›; border: 1px solid #‹hex_color›",
    "npm ERR! code ELIFECYCLE",
    "device build QP1A.190711.020",
    "part number XJ-4410-B, revision C2",
    "job ‹random_id› finished, 0 failures",
    "data:image/png;base64,‹base64_digest›",
    "block hash 0x‹sha256›",
];

pub(crate) fn characters(random: &mut SplitMix64, alphabet: &str, count: usize) -> String {
    let alphabet = alphabet.as_bytes();
    (0..count).map(|_| alphabet[random.below(alphabet.len() as u64) as usize] as char).collect()
}

fn capitalized(word: &str) -> String {
    format!("{}{}", word[..1].to_uppercase(), &word[1..])
}

fn spaced(digits: &str) -> String {
    digits.chars().map(String::from).collect::<Vec<_>>().join(" ")
}

fn pin(random: &mut SplitMix64, format: usize) -> String {
    match format {
        0 | 1 => characters(random, DIGITS, 4),
        2 => characters(random, DIGITS, 6),
        3 => spaced(&characters(random, DIGITS, 4)),
        4 => characters(random, DIGITS, 4) + "#",
        _ => characters(random, DIGITS, 5),
    }
}

fn one_time_code(random: &mut SplitMix64, format: usize) -> String {
    let (first, second) = (characters(random, DIGITS, 3), characters(random, DIGITS, 3));
    match format {
        0 | 1 => first + &second,
        2 => format!("{first} {second}"),
        3 => format!("{first}-{second}"),
        4 => format!("G-{first}{second}"),
        _ => characters(random, DIGITS, 8),
    }
}

fn passphrase(random: &mut SplitMix64, format: usize) -> String {
    let count = if format == 4 { 2 } else { random.between(3, 5) as usize };
    let words: Vec<&str> = (0..count).map(|_| *random.pick(WORDS)).collect();
    match format {
        0 => words.join(" "),
        1 => words.join("-"),
        2 => words.concat(),
        3 => words.iter().map(|word| capitalized(word)).collect(),
        _ => format!("{}{}", words.concat(), random.between(1, 99)),
    }
}

fn chosen_password(random: &mut SplitMix64, format: usize) -> String {
    let (word, other) = (*random.pick(WORDS), *random.pick(WORDS));
    match format {
        0 => format!("{word}{}", random.between(1, 999)),
        1 => format!("{}{}!", capitalized(word), random.between(10, 2030)),
        2 => format!("{word}{other}"),
        3 => format!("{}{}", capitalized(word), capitalized(other)),
        4 => format!("{}_{word}", random.between(10, 99)),
        5 => word.replace('a', "4").replace('e', "3").replace('o', "0") + "!!",
        6 => characters(random, "abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789", 10),
        _ => format!("{word}.{other}.{}", random.between(1, 99)),
    }
}

fn recovery_code(random: &mut SplitMix64, format: usize) -> String {
    let mut group = |length| characters(random, RECOVERY_CHARACTERS, length);
    match format {
        0 => format!("{}-{}", group(4), group(4)),
        1 => format!("{} {}", group(5), group(5)),
        2 => format!("{}-{}", group(5), group(5)).to_uppercase(),
        _ => group(10),
    }
}

pub fn lookalike(slot: &str, random: &mut SplitMix64) -> Option<String> {
    Some(match slot {
        "commit" => random.hex_digits(40),
        "hex_color" => random.hex_digits(6),
        "base64_digest" => characters(random, BASE64, 43),
        "random_id" => characters(random, LETTERS_AND_DIGITS, 16),
        _ => return None,
    })
}

pub fn value(slot: &str, random: &mut SplitMix64, mut pick_format: impl FnMut(&mut SplitMix64, usize) -> usize) -> Option<String> {
    Some(match slot {
        "secret_pin" => {
            let format = pick_format(random, PIN_FORMATS);
            pin(random, format)
        }
        "secret_otp" => {
            let format = pick_format(random, ONE_TIME_CODE_FORMATS);
            one_time_code(random, format)
        }
        "secret_long_pin" => characters(random, DIGITS, 8),
        "secret_phrase" => {
            let format = pick_format(random, PASSPHRASE_FORMATS);
            passphrase(random, format)
        }
        "secret_chosen" => {
            let format = pick_format(random, CHOSEN_PASSWORD_FORMATS);
            chosen_password(random, format)
        }
        "secret_recovery" => {
            let format = pick_format(random, RECOVERY_CODE_FORMATS);
            recovery_code(random, format)
        }
        "secret_bytes" => (0..8).map(|_| characters(random, UPPER_HEX, 2)).collect::<Vec<_>>().join(":"),
        _ => return None,
    })
}
