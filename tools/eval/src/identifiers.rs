use crate::check_digits::{iban_check_digits, luhn_check_digit};
use crate::filler::Filler;
use crate::names;

impl Filler<'_> {
    pub fn phone_number(&mut self) -> String {
        let area = self.random.pick(names::AREA_CODES).to_string();
        let line = format!("01{:02}", self.random.below(100));
        match self.format_index(12) {
            0 => format!("({area}) 555-{line}"),
            1 => format!("{area}-555-{line}"),
            2 => format!("{area}.555.{line}"),
            3 => format!("+1 {area} 555 {line}"),
            4 => format!("+1-{area}-555-{line}"),
            5 => format!("{area}555{line}"),
            6 => format!("+1{area}555{line}"),
            7 => format!("1 ({area}) 555-{line}"),
            8 => format!("{area} 555 {line}"),
            9 => format!("+44 20 7946 0{}", self.random.digits(3)),
            10 => format!("({area})555-{line}"),
            _ => format!("555-{line}"),
        }
    }

    pub fn social_security_number(&mut self) -> String {
        let mut area = self.random.between(1, 899);
        if area == 666 {
            area = 667;
        }
        let group = self.random.between(1, 99);
        let serial = self.random.between(1, 9999);
        let format_index = if self.random.percent_chance(60) { 0 } else { self.format_index(4) };
        match format_index {
            0 => format!("{area:03}-{group:02}-{serial:04}"),
            1 => format!("{area:03}{group:02}{serial:04}"),
            2 => format!("{area:03} {group:02} {serial:04}"),
            _ => format!("{area:03}.{group:02}.{serial:04}"),
        }
    }

    pub fn medical_record_number(&mut self) -> String {
        let format_index = self.format_index(12);
        let random = &mut *self.random;
        match format_index {
            0 => random.digits(8),
            1 => random.number(7),
            2 => format!("E{}", random.digits(7)),
            3 => random.number(10),
            4 => format!("MR{}", random.digits(6)),
            5 => format!("{}{}-{}", random.uppercase_letters(1), random.digits(2), random.digits(5)),
            6 => format!("{}-{}", random.digits(4), random.digits(4)),
            7 => format!("MRN{}", random.digits(7)),
            8 => random.number(9),
            9 => format!("H{}", random.digits(8)),
            10 => format!("PT{}", random.digits(7)),
            _ => format!("{}-{}-{}", random.digits(1), random.digits(3), random.digits(3)),
        }
    }

    pub fn member_id(&mut self) -> String {
        let format_index = self.format_index(8);
        let random = &mut *self.random;
        match format_index {
            0 => format!("{}{}", random.uppercase_letters(3), random.digits(9)),
            1 => format!("MBR{}", random.digits(8)),
            2 => format!("U{}01", random.digits(9)),
            3 => format!("{}{}-01", random.uppercase_letters(3), random.digits(8)),
            4 => format!("H{}", random.digits(10)),
            5 => format!("{}{}{}", random.uppercase_letters(3), random.digits(6), random.uppercase_letters(1)),
            6 => format!("{}-{}", random.uppercase_letters(2), random.digits(8)),
            _ => format!("{}W{}", random.uppercase_letters(3), random.digits(8)),
        }
    }

    pub fn medicare_beneficiary_identifier(&mut self) -> String {
        const LETTERS: &[u8] = b"ACDEFGHJKMNPQRTUVWXY";
        const LETTERS_AND_DIGITS: &[u8] = b"0123456789ACDEFGHJKMNPQRTUVWXY";
        const LAYOUT: &str = "NAxNAxNAANN";
        let mut identifier = String::new();
        for (position, kind) in LAYOUT.chars().enumerate() {
            let character = match kind {
                'N' if position == 0 => (b'1' + self.random.below(9) as u8) as char,
                'N' => (b'0' + self.random.below(10) as u8) as char,
                'A' => *self.random.pick(LETTERS) as char,
                _ => *self.random.pick(LETTERS_AND_DIGITS) as char,
            };
            identifier.push(character);
        }
        if self.random.percent_chance(40) {
            format!("{}-{}-{}", &identifier[0..4], &identifier[4..7], &identifier[7..])
        } else {
            identifier
        }
    }

    pub fn credit_card_number(&mut self) -> String {
        let (prefix, length) = *self.random.pick(&[("4", 16usize), ("4", 16), ("51", 16), ("53", 16), ("55", 16), ("37", 15), ("6011", 16)]);
        let mut number = prefix.to_string();
        number.push_str(&self.random.digits(length - prefix.len() - 1));
        let check_digit = luhn_check_digit(&number);
        number.push_str(&check_digit.to_string());
        match self.format_index(4) {
            0 | 3 => number,
            format_index => {
                let separator = if format_index == 1 { " " } else { "-" };
                if length == 15 {
                    format!("{}{separator}{}{separator}{}", &number[0..4], &number[4..10], &number[10..])
                } else {
                    grouped(&number, 4, separator)
                }
            }
        }
    }

    pub fn ip_address(&mut self) -> String {
        let format_index = self.format_index(6);
        let random = &mut *self.random;
        match format_index {
            0 => format!("192.0.2.{}", random.between(1, 254)),
            1 => format!("198.51.100.{}", random.between(1, 254)),
            2 => format!("203.0.113.{}", random.between(1, 254)),
            3 => format!("2001:db8:{}::{}", random.hex_digits(4), random.hex_digits(3)),
            4 => format!(
                "2001:db8:{}:{}:{}:{}:{}:{}",
                random.hex_digits(4),
                random.hex_digits(4),
                random.hex_digits(4),
                random.hex_digits(4),
                random.hex_digits(4),
                random.hex_digits(4)
            ),
            _ => format!("::ffff:203.0.113.{}", random.between(1, 254)),
        }
    }

    pub fn driver_license(&mut self) -> String {
        let format_index = self.format_index(4);
        let random = &mut *self.random;
        match format_index {
            0 => format!("{}{}", random.uppercase_letters(1), random.digits(7)),
            1 => random.number(9),
            2 => format!("{}{}", random.uppercase_letters(1), random.digits(12)),
            _ => format!("{}{}-{}-{}", random.uppercase_letters(1), random.digits(3), random.digits(4), random.digits(4)),
        }
    }

    pub fn passport_number(&mut self) -> String {
        let random = &mut *self.random;
        if random.percent_chance(50) { random.number(9) } else { format!("{}{}", random.uppercase_letters(1), random.digits(8)) }
    }

    pub fn bank_account_number(&mut self) -> String {
        let digit_count = self.random.between(8, 12) as usize;
        self.random.number(digit_count)
    }

    pub fn individual_taxpayer_number(&mut self) -> String {
        let group = *self.random.pick(&[70u64, 71, 75, 78, 80, 83, 88, 90, 92, 94, 97, 99]);
        format!("9{}-{group}-{}", self.random.digits(2), self.random.digits(4))
    }

    pub fn iban(&mut self) -> String {
        let random = &mut *self.random;
        let (country, account) =
            if random.percent_chance(50) { ("DE", random.digits(18)) } else { ("GB", format!("{}{}", random.uppercase_letters(4), random.digits(14))) };
        let check_digits = iban_check_digits(country, &account);
        let iban = format!("{country}{check_digits:02}{account}");
        if random.percent_chance(50) { grouped(&iban, 4, " ") } else { iban }
    }

    pub fn claim_number(&mut self) -> String {
        match self.format_index(3) {
            0 => format!("CLM-{}", self.random.digits(10)),
            1 => format!("CLM{}", self.random.digits(9)),
            _ => self.random.number(11),
        }
    }

    pub fn prescription_number(&mut self) -> String {
        match self.format_index(3) {
            0 => format!("RX{}", self.random.digits(7)),
            1 => format!("RX-{}", self.random.digits(8)),
            _ => self.random.number(8),
        }
    }

    pub fn prior_authorization_number(&mut self) -> String {
        if self.random.percent_chance(60) { format!("PA{}", self.random.digits(8)) } else { self.random.number(9) }
    }

    pub fn referral_number(&mut self) -> String {
        if self.random.percent_chance(60) { format!("REF-{}", self.random.digits(8)) } else { format!("REF{}", self.random.digits(9)) }
    }
}

pub fn grouped(text: &str, group_size: usize, separator: &str) -> String {
    let mut grouped = String::new();
    for (index, character) in text.chars().enumerate() {
        if index > 0 && index % group_size == 0 {
            grouped.push_str(separator);
        }
        grouped.push(character);
    }
    grouped
}
