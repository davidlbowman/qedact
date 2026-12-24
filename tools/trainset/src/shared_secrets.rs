use random::SplitMix64;

use crate::templates::Family;

pub const SECRET_FAMILIES: &[Family] = &[
    Family { weight: 34, header_percent: 0, templates: SHORT_CODES },
    Family { weight: 24, header_percent: 0, templates: PHRASES },
    Family { weight: 34, header_percent: 0, templates: LOGINS },
    Family { weight: 26, header_percent: 10, templates: MACHINE_LOGINS },
    Family { weight: 52, header_percent: 5, templates: NOT_SECRETS },
];

const DIGITS: &str = "0123456789";
const LETTERS_AND_DIGITS: &str = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
const HEX: &str = "0123456789abcdef";
const GENERATED: &str = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%^&*?-_+";

const WORDS: &[&str] = &[
    "acorn", "alpine", "amber", "apron", "arrow", "autumn", "badger", "bagel", "bamboo", "banjo", "barrel", "beacon", "beaver", "berry", "blanket", "blossom",
    "bottle", "bronze", "bucket", "butter", "button", "cactus", "camel", "carpet", "carrot", "castle", "cedar", "cement", "cherry", "chimney", "cider", "circus",
    "clover", "cobalt", "coffee", "comet", "cookie", "coral", "cotton", "cougar", "cradle", "crayon", "cricket", "crystal", "curtain", "dagger", "daisy", "denim",
    "diesel", "dragon", "drizzle", "eagle", "ember", "fabric", "fender", "fiddle", "flannel", "forest", "fossil", "freckle", "galaxy", "garlic", "ginger", "goblin",
    "granite", "guitar", "hazel", "helmet", "hockey", "honey", "igloo", "ivory", "jasper", "jelly", "jigsaw", "juniper", "kayak", "kernel", "kiwi", "lagoon",
    "lobster", "lotus", "maple", "marble", "meadow", "melon", "mitten", "monkey", "muffin", "nectar", "nickel", "nutmeg", "olive", "onion", "orchid", "otter",
    "oyster", "panda", "papaya", "parrot", "peanut", "pebble", "pelican", "penguin", "pepper", "pigeon", "pillow", "pirate", "planet", "plaster", "pocket", "popcorn",
    "potato", "puzzle", "rabbit", "raccoon", "radish", "raven", "river", "robot", "sailor", "salmon", "shadow", "silver", "spider", "spinach", "sponge", "squirrel",
    "stapler", "summer", "sunset", "swan", "tango", "teapot", "tiger", "toaster", "tomato", "tractor", "trumpet", "tulip", "tundra", "turtle", "vanilla", "walnut",
    "walrus", "whisker", "willow", "winter", "wizard", "yogurt", "zebra",
];
const LINKING_WORDS: &[&str] = &["the", "my", "and", "in", "on", "loves", "eats", "over", "under", "with", "never", "always", "blue", "red", "tiny", "old"];

const SHORT_CODES: &[&str] = &[
    "code for the front door: ‹secret_code›",
    "front door ‹secret_code›, side door ‹secret_code›",
    "‹secret_code› opens the shed",
    "the keypad wants ‹secret_code› followed by the green button",
    "building entry ‹secret_code›, then take the lift to ‹small›",
    "gate: ‹secret_code›",
    "Gate PIN ‹secret_code›. Lock up when you leave please",
    "you can let yourself in with ‹secret_code›",
    "the storage unit is number ‹number› and its lock is set to ‹secret_code›",
    "bike lock ‹secret_code›",
    "suitcase opens at ‹secret_code›",
    "safe in the office, dial ‹secret_code›",
    "alarm panel by the stairs, ‹secret_code› to disarm it",
    "disarm with ‹secret_code› within ‹minutes› seconds",
    "house alarm is ‹secret_code› if it goes off",
    "PIN ‹secret_code›",
    "pin is ‹secret_code›",
    "my pin's ‹secret_code› dont lose the card",
    "her debit card, ‹secret_code› is the pin",
    "ATM pin ‹secret_code›, take out ‹number› max",
    "SIM pin ‹secret_code›",
    "PUK code: ‹secret_long_code›",
    "to unlock my phone type ‹secret_code›",
    "iPad passcode ‹secret_code›",
    "laptop pin ‹secret_code› sorry it logs out fast",
    "screen lock: ‹secret_code›",
    "‹given› said the lock code was ‹secret_code› last week",
    "the caretaker changed it, now it's ‹secret_code›",
    "key box code ‹secret_code›, box is behind the ‹word›",
    "conference bridge ‹any_phone›, participant code ‹secret_long_code›#",
    "Meeting passcode: ‹secret_code›",
    "Meeting ID ‹big_number› Passcode ‹secret_code›",
    "join with ID ‹big_number› and pin ‹secret_code›",
    "moderator pin ‹secret_code›#, everyone else just waits",
    "‹secret_otp› is your ‹brand› code",
    "‹secret_otp› is your one-time passcode. Do not share it with anybody.",
    "Your security code: ‹secret_otp›",
    "Your login code is ‹secret_otp› and is valid for ‹minutes› minutes",
    "enter code ‹secret_otp› to confirm it was you",
    "sms says ‹secret_otp›",
    "can you read me the code? ‹secret_otp›",
    "the authenticator shows ‹secret_otp› right now",
    "MFA token ‹secret_otp› accepted for ‹handle›",
    "otp=‹secret_otp› channel=sms",
    "{\"otp\": \"‹secret_otp›\", \"attempt\": ‹small›}",
    "it texted me ‹secret_otp›, is that the right one",
    "password reset pin ‹secret_otp›",
    "Recovery codes, use each once:\n1. ‹secret_recovery›\n2. ‹secret_recovery›\n3. ‹secret_recovery›",
    "one of my recovery codes is ‹secret_recovery›",
    "account recovery key ‹secret_recovery›",
    "Here are your backup codes\n‹secret_recovery›\n‹secret_recovery›",
    "invite code for the family plan ‹secret_recovery›",
    "pairing pin ‹secret_code› shows up on the tv",
    "pairing key ‹secret_bytes› stored for the headset",
    "bond key=‹secret_bytes› peer=‹hex8›",
    "zigbee install code ‹secret_bytes›",
    "the elevator needs ‹secret_code› after ‹clock›",
    "parking garage ‹secret_code›, spot ‹small›",
    "‹secret_code› for the gym lockers",
    "pool gate code this month: ‹secret_code›",
    "cabin lockbox says ‹secret_code› not ‹secret_code›",
    "tell the courier ‹secret_code›",
    "the cleaner has ‹secret_code›, give ‹given› a different one",
    "medicine cabinet ‹secret_code›, narcotics drawer ‹secret_code›",
    "staff room door code ‹secret_code› changes on the ‹small›th",
    "Badge ‹number› pin ‹secret_code›",
    "voice mailbox pin ‹secret_code›",
    "is ‹secret_code› too easy for a pin?",
    "change my pin from ‹secret_code› to ‹secret_code›",
    "we picked ‹secret_code› because it is easy to remember, for the back gate",
];

const PHRASES: &[&str] = &[
    "home wifi: ‹secret_phrase›",
    "WiFi password: ‹secret_phrase›",
    "the wifi key's ‹secret_phrase›",
    "wifi name ‹word›net, pass ‹secret_phrase›",
    "SSID ‹word›-home / ‹secret_phrase›",
    "connect to ‹word›_guest and put in ‹secret_phrase›",
    "ours is ‹secret_phrase› for the internet",
    "hotspot: ‹secret_phrase›",
    "wpa2 passphrase ‹secret_phrase›",
    "wpa_passphrase=‹secret_phrase›",
    "\"passphrase\": \"‹secret_phrase›\"",
    "passphrase=\"‹secret_phrase›\"",
    "psk=\"‹secret_phrase›\"",
    "psk: ‹secret_phrase›",
    "key passphrase is ‹secret_phrase› (spaces matter)",
    "My passphrase used to be ‹secret_phrase›, too short?",
    "bitlocker prompt wants ‹secret_phrase›",
    "encrypted usb, unlock it with ‹secret_phrase›",
    "gpg asks for a phrase, give it ‹secret_phrase›",
    "the keepass master password is ‹secret_phrase›",
    "master password ‹secret_phrase›",
    "password manager: ‹secret_phrase›",
    "sign in to the family laptop with ‹secret_phrase›",
    "‹secret_phrase› is the password for the photo album",
    "‹secret_phrase› <- wifi",
    "the password is ‹secret_phrase›, all one word",
    "the password is the four words ‹secret_phrase›",
    "admin / ‹secret_phrase›",
    "admin password on the camera: ‹secret_phrase›",
    "nas login is admin with ‹secret_phrase›",
    "secret question answer: ‹secret_phrase›",
    "seed phrase ‹secret_seed›",
    "wallet recovery phrase:\n‹secret_seed›",
    "for the shared folder use ‹secret_phrase›",
    "tell ‹given› the new wifi one, ‹secret_phrase›",
    "we changed it to ‹secret_phrase› last night",
    "type it exactly: ‹secret_phrase›",
    "Password hint: my cat. Password: ‹secret_phrase›",
    "the zip opens with ‹secret_phrase›",
    "the pdf is locked, ‹secret_phrase› opens it",
    "unlock: ‹secret_phrase›",
    "vault passphrase rotated to ‹secret_phrase›",
];

const LOGINS: &[&str] = &[
    "password is ‹secret_chosen›",
    "the password's ‹secret_chosen›",
    "passwd ‹secret_chosen›",
    "pw: ‹secret_chosen›",
    "pw ‹secret_chosen›",
    "pwd=‹secret_chosen›",
    "pass: ‹secret_chosen›",
    "passwort ist ‹secret_chosen›",
    "la contraseña es ‹secret_chosen›",
    "contraseña: ‹secret_chosen›",
    "le mot de passe est ‹secret_chosen›",
    "a senha é ‹secret_chosen›",
    "user ‹handle› password ‹secret_chosen›",
    "user: ‹handle›\npw: ‹secret_chosen›",
    "Username: ‹handle›\nPassword: ‹secret_chosen›",
    "‹handle› ‹secret_chosen›",
    "‹handle›/‹secret_chosen›",
    "‹handle› : ‹secret_chosen› should work on the test box",
    "log in as ‹handle› with ‹secret_chosen›",
    "login with ‹secret_chosen›, not the old one",
    "it was ‹secret_chosen› and now its ‹secret_chosen›",
    "either ‹secret_chosen› or ‹secret_chosen›, i forget",
    "maybe ‹secret_chosen›? or ‹secret_chosen› with a capital",
    "did you try ‹secret_chosen›",
    "try ‹secret_chosen› instead",
    "‹secret_chosen› didnt work",
    "‹secret_chosen› worked thanks",
    "nope its ‹secret_chosen› now",
    "still ‹secret_chosen›",
    "my password ‹secret_chosen› got rejected as too weak",
    "is ‹secret_chosen› a good password?",
    "someone guessed ‹secret_chosen› so I need a stronger one",
    "how strong is \"‹secret_chosen›\"",
    "I always go with ‹secret_chosen› for shopping sites",
    "he wrote ‹secret_chosen› on a sticky note under the keyboard",
    "‹given› uses ‹secret_chosen› everywhere",
    "hey ‹given›, spotify is ‹handle› and ‹secret_chosen›",
    "disney plus: ‹handle›, ‹secret_chosen›",
    "the streaming account pass is ‹secret_chosen›",
    "the printer admin page takes ‹secret_chosen›",
    "router: admin ‹secret_chosen›",
    "router page is at ‹ip›, admin and then ‹secret_chosen›",
    "vpn password ‹secret_chosen› expires on ‹event_date›",
    "vpn: ‹handle› + ‹secret_chosen› + the app",
    "we reset ‹person›'s password to ‹secret_chosen›",
    "Your temporary password: ‹secret_chosen›",
    "Your new password is ‹secret_chosen›. Change it after you log in.",
    "temp pw ‹secret_chosen› good for ‹minutes› minutes",
    "I have reset it. The new one is ‹secret_chosen›",
    "initial password for the new hire: ‹secret_chosen›",
    "Agent: I set it to ‹secret_chosen› for you.",
    "Customer: I am typing ‹secret_chosen› and nothing happens",
    "ticket ‹number›: user pasted password ‹secret_chosen› in chat, please rotate",
    "ok the pass for the db is ‹secret_chosen› dont commit it",
    "db password on dev is ‹secret_chosen›",
    "set the root password to ‹secret_chosen› and restart",
    "Use password ‹secret_chosen› for the demo tenant",
    "demo account ‹handle› / ‹secret_chosen›",
    "The credentials you asked for:\n- user: ‹handle›\n- password: ‹secret_chosen›",
    "| ‹service› | ‹handle› | ‹secret_chosen› |",
    "‹service›,‹handle›,‹secret_chosen›",
    "api key for the sandbox ‹secret_opaque›",
    "the token is ‹secret_opaque›, it lasts a week",
    "here's the key: ‹secret_opaque›",
    "paste ‹secret_opaque› into the settings page",
    "license key ‹secret_license›",
    "activation code: ‹secret_license›",
    "product key ‹secret_license› goes in the installer",
];

const MACHINE_LOGINS: &[&str] = &[
    "mysql -h ‹host› -u app -p‹secret_chosen›",
    "mysql --user=app --password=‹secret_chosen› ‹table›",
    "PGPASSWORD=‹secret_chosen› psql -h ‹host› -U app",
    "PGPASSWORD='‹secret_chosen›' pg_dump ‹table›",
    "curl --user ‹handle›:‹secret_chosen› https://‹host›/health",
    "curl -s -u 'svc:‹secret_chosen›' http://‹host›/api",
    "wget --http-user=svc --http-password=‹secret_chosen› https://‹host›/file",
    "sshpass -p ‹secret_chosen› ssh ops@‹host›",
    "sshpass -p \"‹secret_chosen›\" rsync -a out/ ops@‹host›:/data",
    "CREATE USER app WITH PASSWORD '‹secret_chosen›'",
    "CREATE USER 'app'@'localhost' IDENTIFIED BY '‹secret_chosen›'",
    "ALTER ROLE app PASSWORD '‹secret_chosen›'",
    "SET PASSWORD FOR 'app' = '‹secret_chosen›'",
    "identified by \"‹secret_chosen›\" default tablespace users",
    "INSERT INTO accounts (login, password) VALUES ('‹handle›', '‹secret_chosen›')",
    "UPDATE accounts SET password = '‹secret_chosen›' WHERE login = '‹handle›'",
    "htpasswd -bc users ‹handle› ‹secret_chosen›",
    "docker login ‹host› --username ci --password ‹secret_chosen›",
    "redis-cli -h ‹host› -a '‹secret_chosen›'",
    "requirepass ‹secret_chosen›",
    "mongosh -u app -p ‹secret_chosen› --host ‹host›",
    "ldapsearch -D cn=admin -w ‹secret_chosen› -b dc=corp",
    "7z x archive.7z -p‹secret_chosen›",
    "unzip -P ‹secret_chosen› archive.zip",
    "gpg --batch --passphrase ‹secret_chosen› -d data.gpg",
    "openssl pkcs12 -in cert.pfx -passin pass:‹secret_chosen›",
    "keytool -list -keystore app.jks -storepass ‹secret_chosen›",
    "smbclient //‹host›/share -U ‹handle›%‹secret_chosen›",
    "net user ‹handle› ‹secret_chosen› /add",
    "echo '‹handle›:‹secret_chosen›' | chpasswd",
    "echo \"‹secret_chosen›\" | passwd --stdin ‹handle›",
    "kinit ‹handle› <<< ‹secret_chosen›",
    "su: tried ‹secret_chosen› for root, authentication failure",
    "expect \"assword:\" { send \"‹secret_chosen›\\r\" }",
    "variable \"admin_password\" { default = \"‹secret_chosen›\" }",
    "default = \"‹secret_chosen›\" # admin password",
    "WiFi.begin(ssid, \"‹secret_phrase›\")",
    "const char* pass = \"‹secret_phrase›\";",
    "ssid: ‹word›\nkey: ‹secret_phrase›",
    "nmcli dev wifi connect ‹word› password ‹secret_phrase›",
    "wpa_passphrase ‹word› ‹secret_phrase›",
    "creds = (\"‹handle›\", \"‹secret_chosen›\")",
    "auth=('svc', '‹secret_chosen›')",
    "login(\"‹handle›\", \"‹secret_chosen›\")",
    "conn = connect(host='‹host›', user='app', passwd='‹secret_chosen›')",
    "Server=‹host›;Database=‹table›;User Id=sa;Password=‹secret_chosen›;",
    "jdbc:sqlserver://‹host›;user=sa;password=‹secret_chosen›",
    "data:\n  password: ‹secret_base64›\n  username: YXBw",
    "kubectl create secret generic db --from-literal=password=‹secret_chosen›",
    "locals: {'user': '‹handle›', 'pwd': '‹secret_chosen›', 'retry': ‹small›}",
    "DEBUG auth attempt user=‹handle› secret=‹secret_chosen› ok=false",
    "Set-Cookie: sid=‹secret_opaque›; HttpOnly",
    "?reset_token=‹secret_opaque›",
    "X-Api-Key: ‹secret_opaque›",
    "SERVICE_TOKEN=‹secret_opaque›",
    "tool result: password for ‹service› is ‹secret_chosen›",
    "I found the database password in the config, it is ‹secret_chosen›.",
];

const NOT_SECRETS: &[&str] = &[
    "code ‹number› means timeout",
    "it returned status ‹http_status› with code ‹number›",
    "country code +‹digits2›",
    "postal code missing for ‹number› rows",
    "discount code ‹WORD› ends tonight",
    "use coupon ‹WORD›‹digits2› for free shipping",
    "flight ‹number› boards at gate ‹small›",
    "we are at gate ‹digits2›, door B",
    "room ‹number›, second door on the right",
    "table for ‹small› at ‹clock›",
    "invoice ‹number› for ‹amount›",
    "tracking number ‹big_number›",
    "‹number› steps today",
    "bus ‹number› leaves every ‹minutes› minutes",
    "about ‹number› people came",
    "the total was ‹amount› for ‹small› of them",
    "‹small› ‹small› ‹small› go",
    "count to ‹number›",
    "born in ‹event_year›",
    "I forgot the wifi password",
    "what's the wifi password?",
    "can you send me the door code",
    "the password is wrong",
    "my password isn't working",
    "password must contain a number and a capital letter",
    "passwords are hashed before they are stored",
    "please reset my password",
    "the reset link expired",
    "login failed for ‹service›",
    "the login screen is blank on ‹brand›",
    "don't write your pin on the card",
    "which pin does the led go to? pin ‹small› or pin ‹digits2›",
    "pin ‹library› to ‹version›",
    "pinned ‹library›==‹version›",
    "a pin in the hinge broke",
    "the door is locked and nobody has the key",
    "press any key to start",
    "sort by key, then by value",
    "the key change in the second verse is lovely",
    "public key algorithm and key length explained",
    "token count ‹number›, limit ‹big_number›",
    "each token costs money",
    "secret santa is on the ‹small›th",
    "a pass for the museum costs ‹amount›",
    "pass the ‹word› please",
    "the ‹word› and the ‹word› are in the kitchen",
    "I saw a ‹word› next to the ‹word› yesterday",
    "my ‹word› ate the ‹word›",
    "recipe: ‹word›, ‹word› and a little ‹word›",
    "a ‹word› with a ‹word› pattern, size ‹digits2›",
    "paint it ‹word› or ‹word›",
    "‹word› ‹word› ‹word›",
    "the project is called ‹Word›",
    "branch ‹word›-‹word›-‹digits2› merged",
    "container ‹word›_‹word› exited",
    "server ‹word›‹digits2› is back up",
    "hostname ‹word›-‹digits2›.internal",
    "commit ‹sha› reverted",
    "sha256:‹sha›‹hex8› verified",
    "etag ‹hex8›",
    "request_id=‹uuid› trace=‹hex8›",
    "build ‹hex8› promoted to ‹region›",
    "session expired, trace id ‹sha›",
    "fingerprint SHA256:‹opaque_plain›",
    "integrity=\"sha512-‹opaque_plain›\"",
    "client_id=‹hex8›‹hex8› scope=read",
    "cursor=‹opaque_plain› page=‹small›",
    "password=os.getenv('DB_PASS')",
    "password: \"{{ vault_password }}\"",
    "password=********",
    "PASSWORD=changeme # placeholder",
    "secretName: ‹service›-tls",
    "mysql -h ‹host› -u app -p",
    "psql -p ‹pid› -h ‹host›",
    "ssh -p ‹pid› ops@‹host›",
    "docker run -p ‹pid›:80 ‹service›",
    "mkdir -p /srv/‹word›/‹word›",
    "tar -xzf ‹word›.tar.gz -C /opt",
    "curl -u $USER https://‹host›/health",
    "CREATE USER app NOLOGIN",
    "GRANT SELECT ON ‹table› TO reader",
    "wrong pin, ‹small› tries left",
    "code sent to your phone",
    "did the code arrive yet?",
    "enter the code from the text message",
    "the meeting is at ‹clock› in room ‹digits2›",
    "sign-in by ‹handle› at ‹ip›",
    "user ‹handle› has role ‹role›",
    "username ‹handle› is taken",
    "chapter ‹small›, page ‹digits2›",
    "score ‹digits2› to ‹digits2› at half time",
    "serial number ‹big_number› is under warranty",
    "model ‹Word› ‹digits2›, color ‹word›",
    "it weighs ‹number› grams",
    "it's ‹clock› here",
    "sure, ‹small› or ‹small› works",
    "try restarting it",
    "still broken after the update to ‹version›",
    "did you try turning it off and on",
    "use the ‹word› one instead",
];

fn characters(random: &mut SplitMix64, alphabet: &str, count: usize) -> String {
    let alphabet = alphabet.as_bytes();
    (0..count).map(|_| alphabet[random.below(alphabet.len() as u64) as usize] as char).collect()
}

pub(crate) fn capitalized(word: &str) -> String {
    format!("{}{}", word[..1].to_uppercase(), &word[1..])
}

fn short_code(random: &mut SplitMix64) -> String {
    let length = *random.pick(&[3usize, 4, 4, 4, 4, 5, 6, 6]);
    let digits = characters(random, DIGITS, length);
    match random.below(12) {
        0 | 1 => digits.chars().map(String::from).collect::<Vec<_>>().join(" "),
        2 => digits.chars().map(String::from).collect::<Vec<_>>().join("-"),
        3 => digits + "#",
        4 => format!("#{digits}"),
        5 => format!("*{digits}#"),
        6 => format!("{}{digits}", random.uppercase_letters(1)),
        7 => format!("{digits}{}", random.uppercase_letters(1)),
        _ => digits,
    }
}

fn one_time_code(random: &mut SplitMix64) -> String {
    let six = characters(random, DIGITS, 6);
    match random.below(10) {
        0 => format!("{} {}", &six[..3], &six[3..]),
        1 => format!("{}-{}", &six[..3], &six[3..]),
        2 => format!("{} {} {}", &six[..2], &six[2..4], &six[4..]),
        3 => format!("{}-{six}", random.uppercase_letters(1)),
        4 => characters(random, DIGITS, 4),
        5 => characters(random, DIGITS, 8),
        6 => characters(random, "ABCDEFGHJKMNPQRSTUVWXYZ23456789", 6),
        _ => six,
    }
}

fn phrase(random: &mut SplitMix64) -> String {
    let count = random.between(2, 6) as usize;
    let linking_percent = *random.pick(&[0u64, 0, 0, 40]);
    let words: Vec<&str> = (0..count).map(|_| if random.percent_chance(linking_percent) { *random.pick(LINKING_WORDS) } else { *random.pick(WORDS) }).collect();
    match random.below(12) {
        0..=3 => words.join(" "),
        4 | 5 => words.join("-"),
        6 => words.join("_"),
        7 => words.join("."),
        8 => words.concat(),
        9 => words.iter().map(|word| capitalized(word)).collect(),
        10 => words.iter().map(|word| capitalized(word)).collect::<Vec<_>>().join(" "),
        _ => format!("{}{}", words.concat(), random.between(1, 2031)),
    }
}

fn leet(word: &str, random: &mut SplitMix64) -> String {
    let swaps = [('a', "@"), ('e', "3"), ('i', "1"), ('o', "0"), ('s', "$"), ('t', "7")];
    word.chars()
        .map(|character| match swaps.iter().find(|(from, _)| *from == character) {
            Some((_, to)) if random.percent_chance(70) => to.to_string(),
            _ => character.to_string(),
        })
        .collect()
}

fn chosen_password(random: &mut SplitMix64) -> String {
    let (word, other) = (*random.pick(WORDS), *random.pick(WORDS));
    let symbol = *random.pick(&["!", "!!", "@", "#", "$", "?", "*", ".", "&"]);
    match random.below(16) {
        0 | 1 => format!("{word}{}", random.between(1, 9999)),
        2 | 3 => format!("{}{}{symbol}", capitalized(word), random.between(1, 2031)),
        4 => format!("{word}{other}"),
        5 => format!("{}{}{}", capitalized(word), capitalized(other), random.between(1, 99)),
        6 => format!("{word}{symbol}{}", random.between(1, 999)),
        7 => leet(word, random) + &random.below(100).to_string(),
        8 => capitalized(&leet(word, random)) + symbol,
        9 => format!("{}{word}", random.between(10, 999)),
        10 => format!("{word}-{other}-{}", random.between(10, 99)),
        11 => word.to_string(),
        12 => format!("{word}{}{other}", *random.pick(&["_", ".", "+", "4", "2"])),
        13 => {
            let length = random.between(8, 18) as usize;
            characters(random, LETTERS_AND_DIGITS, length)
        }
        _ => {
            let length = random.between(8, 20) as usize;
            characters(random, GENERATED, length)
        }
    }
}

fn opaque(random: &mut SplitMix64) -> String {
    let length = random.between(16, 48) as usize;
    match random.below(4) {
        0 => characters(random, HEX, length),
        1 => format!("{}_{}", random.pick(&["tok", "key", "sec", "app", "prod", "api"]), characters(random, LETTERS_AND_DIGITS, length)),
        _ => characters(random, LETTERS_AND_DIGITS, length),
    }
}

fn groups(random: &mut SplitMix64, alphabet: &str, count: usize, length: usize, separator: &str) -> String {
    (0..count).map(|_| characters(random, alphabet, length)).collect::<Vec<_>>().join(separator)
}

pub fn secret(slot: &str, random: &mut SplitMix64) -> Option<String> {
    Some(match slot {
        "secret_code" => short_code(random),
        "secret_long_code" => {
            let length = random.between(7, 10) as usize;
            characters(random, DIGITS, length)
        }
        "secret_otp" => one_time_code(random),
        "secret_phrase" => phrase(random),
        "secret_seed" => (0..12).map(|_| *random.pick(WORDS)).collect::<Vec<_>>().join(" "),
        "secret_chosen" => chosen_password(random),
        "secret_opaque" => opaque(random),
        "secret_license" => groups(random, "ABCDEFGHJKMNPQRSTUVWXYZ23456789", 4, 5, "-"),
        "secret_recovery" => {
            let (count, length) = *random.pick(&[(2usize, 4usize), (2, 5), (3, 4), (1, 8), (1, 12)]);
            let separator = *random.pick(&["-", "-", " "]);
            let alphabet = *random.pick(&["abcdefghijkmnpqrstuvwxyz23456789", "ABCDEFGHJKMNPQRSTUVWXYZ23456789", DIGITS]);
            groups(random, alphabet, count, length, separator)
        }
        "secret_bytes" => {
            let separator = *random.pick(&[":", " ", "-", ""]);
            let count = *random.pick(&[8usize, 16]);
            groups(random, HEX, count, 2, separator)
        }
        "secret_base64" => characters(random, LETTERS_AND_DIGITS, 14) + "==",
        _ => return None,
    })
}

pub fn harmless(slot: &str, random: &mut SplitMix64) -> Option<String> {
    Some(match slot {
        "word" => random.pick(WORDS).to_string(),
        "Word" => capitalized(random.pick(WORDS)),
        "WORD" => random.pick(WORDS).to_uppercase(),
        "sha" => characters(random, HEX, 40),
        "filler" => {
            let length = random.between(4, 11) as usize;
            characters(random, LETTERS_AND_DIGITS, length)
        }
        "opaque_plain" => characters(random, LETTERS_AND_DIGITS, 43),
        _ => return None,
    })
}
