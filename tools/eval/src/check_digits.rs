pub fn luhn_check_digit(digits: &str) -> u32 {
    let mut sum = 0;
    for (position_from_right, digit) in digits.bytes().rev().enumerate() {
        let mut value = (digit - b'0') as u32;
        if position_from_right % 2 == 0 {
            value *= 2;
            if value > 9 {
                value -= 9;
            }
        }
        sum += value;
    }
    (10 - sum % 10) % 10
}

pub fn iban_check_digits(country: &str, account: &str) -> u32 {
    let mut digits = String::new();
    for character in account.chars().chain(country.chars()) {
        if character.is_ascii_digit() {
            digits.push(character);
        } else {
            digits.push_str(&((character as u32) - ('A' as u32) + 10).to_string());
        }
    }
    digits.push_str("00");
    let mut remainder: u64 = 0;
    for digit in digits.bytes() {
        remainder = (remainder * 10 + (digit - b'0') as u64) % 97;
    }
    98 - remainder as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_numbers_pass_luhn() {
        assert_eq!(luhn_check_digit("7992739871"), 3);
    }

    #[test]
    fn iban_check_digits_match_the_textbook_gb82_west_example() {
        assert_eq!(iban_check_digits("GB", "WEST12345698765432"), 82);
    }
}
