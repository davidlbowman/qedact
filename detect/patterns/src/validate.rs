pub fn without_chars(text: &str, removed: &[char]) -> String {
    text.chars().filter(|character| !removed.contains(character)).collect()
}

pub fn passes_luhn(text: &str) -> bool {
    let digits = without_chars(text, &['-', ' ']);
    let mut sum = 0u32;
    for (position_from_right, character) in digits.chars().rev().enumerate() {
        let Some(digit) = character.to_digit(10) else { return false };
        sum += if position_from_right % 2 == 1 {
            let doubled = digit * 2;
            doubled / 10 + doubled % 10
        } else {
            digit
        };
    }
    sum % 10 == 0
}

pub fn is_invalid_ssn(text: &str) -> bool {
    let mut delimiters: Vec<char> = Vec::new();
    for character in text.chars() {
        if matches!(character, '.' | '-' | ' ') && !delimiters.contains(&character) {
            delimiters.push(character);
        }
    }
    if delimiters.len() > 1 {
        return true;
    }
    let digits: String = text.chars().filter(|character| character.is_ascii_digit()).collect();
    let bytes = digits.as_bytes();
    if bytes.is_empty() || bytes.iter().all(|&byte| byte == bytes[0]) {
        return true;
    }
    let area = bytes.get(..3);
    let group = bytes.get(3..5);
    let serial = bytes.get(5..);
    if group == Some(b"00".as_slice()) || serial == Some(b"0000".as_slice()) {
        return true;
    }
    if area == Some(b"000".as_slice()) || area == Some(b"666".as_slice()) {
        return true;
    }
    matches!(digits.as_str(), "123456789" | "987654320" | "078051120")
}

pub fn is_invalid_mac_address(text: &str) -> bool {
    let hex_digits = without_chars(text, &[':', '-', '.']).to_ascii_uppercase();
    if hex_digits.len() != 12 || !hex_digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return true;
    }
    hex_digits == "FFFFFFFFFFFF" || hex_digits == "000000000000"
}

pub fn is_invalid_uuid(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower == "00000000-0000-0000-0000-000000000000" {
        return true;
    }
    let groups: Vec<&str> = lower.split('-').collect();
    if groups.len() != 5 || groups.iter().any(|group| group.is_empty()) {
        return true;
    }
    let version = groups[2].as_bytes()[0];
    let variant = groups[3].as_bytes()[0];
    !(b'1'..=b'8').contains(&version) || !matches!(variant, b'8' | b'9' | b'a' | b'b')
}

pub fn is_valid_dea_number(text: &str) -> bool {
    let without_separators = without_chars(text, &['-', ' ']);
    let digits: Option<Vec<u32>> = without_separators.chars().skip(2).map(|character| character.to_digit(10)).collect();
    let Some(mut digits) = digits else { return false };
    let Some(check_digit) = digits.pop() else { return false };
    let count = digits.len();
    let mut doubled_sum = 0;
    let mut plain_sum = 0;
    for (position, digit) in digits.iter().enumerate() {
        if (count - 1 - position) % 2 == 0 {
            doubled_sum += digit;
        } else {
            plain_sum += digit;
        }
    }
    (2 * doubled_sum + plain_sum) % 10 == check_digit % 10
}

pub fn is_invalid_ip_address(text: &str) -> bool {
    !(is_interface(text, is_ipv4_address, 32) || is_interface(text, is_ipv6_address, 128))
}

fn is_interface(text: &str, is_address: fn(&str) -> bool, max_prefix_length: u32) -> bool {
    let parts: Vec<&str> = text.split('/').collect();
    match parts.as_slice() {
        [address] => is_address(address),
        [address, prefix_length] => is_address(address) && is_prefix_length_at_most(prefix_length, max_prefix_length),
        _ => false,
    }
}

fn is_prefix_length_at_most(prefix_length: &str, max: u32) -> bool {
    !prefix_length.is_empty()
        && prefix_length.bytes().all(|byte| byte.is_ascii_digit())
        && prefix_length.parse::<u32>().map(|length| length <= max).unwrap_or(false)
}

fn is_ipv4_address(text: &str) -> bool {
    let octets: Vec<&str> = text.split('.').collect();
    octets.len() == 4
        && octets.iter().all(|octet| {
            !octet.is_empty()
                && octet.len() <= 3
                && octet.bytes().all(|byte| byte.is_ascii_digit())
                && (octet.len() == 1 || !octet.starts_with('0'))
                && octet.parse::<u32>().map(|value| value <= 255).unwrap_or(false)
        })
}

fn is_ipv6_address(text: &str) -> bool {
    let address = match text.split_once('%') {
        Some((address, zone)) => {
            if zone.is_empty() || zone.contains('%') {
                return false;
            }
            address
        }
        None => text,
    };
    if address.is_empty() {
        return false;
    }
    let mut parts: Vec<&str> = address.split(':').collect();
    if parts.len() < 3 {
        return false;
    }
    if parts[parts.len() - 1].contains('.') {
        let embedded_ipv4 = parts.pop().unwrap_or("");
        if !is_ipv4_address(embedded_ipv4) {
            return false;
        }
        parts.push("0");
        parts.push("0");
    }
    if parts.len() > 9 {
        return false;
    }
    let count = parts.len();
    let mut compressed_at = None;
    for index in 1..count - 1 {
        if parts[index].is_empty() {
            if compressed_at.is_some() {
                return false;
            }
            compressed_at = Some(index);
        }
    }
    let (hextets_before, hextets_after) = match compressed_at {
        Some(index) => {
            let mut before = index;
            let mut after = count - index - 1;
            if parts[0].is_empty() {
                before -= 1;
                if before > 0 {
                    return false;
                }
            }
            if parts[count - 1].is_empty() {
                after -= 1;
                if after > 0 {
                    return false;
                }
            }
            if before + after > 7 {
                return false;
            }
            (before, after)
        }
        None => {
            if count != 8 || parts[0].is_empty() || parts[count - 1].is_empty() {
                return false;
            }
            (count, 0)
        }
    };
    let is_hextet = |part: &&str| !part.is_empty() && part.len() <= 4 && part.bytes().all(|byte| byte.is_ascii_hexdigit());
    parts[..hextets_before].iter().all(is_hextet) && parts[count - hextets_after..].iter().all(is_hextet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_card_numbers_with_luhn() {
        assert!(passes_luhn("4111 1111 1111 1111"));
        assert!(passes_luhn("5500-0000-0000-0004"));
        assert!(!passes_luhn("4111 1111 1111 1112"));
    }

    #[test]
    fn refuses_ssns_presidio_refuses() {
        assert!(!is_invalid_ssn("536-90-4399"));
        assert!(is_invalid_ssn("536-90.4399"));
        assert!(is_invalid_ssn("000-12-3456"));
        assert!(is_invalid_ssn("666-12-3456"));
        assert!(is_invalid_ssn("536-00-4399"));
        assert!(is_invalid_ssn("536-90-0000"));
        assert!(is_invalid_ssn("111-11-1111"));
        assert!(is_invalid_ssn("123-45-6789"));
    }

    #[test]
    fn checks_ip_addresses_as_pythons_ipaddress_does() {
        for valid in ["1.2.3.4", "10.0.0.1/8", "::", "::1", "fe80::1%eth0", "2001:db8::8a2e:370:7334", "::ffff:1.2.3.4", "1:2:3:4:5:6:7:8", "1::/64"] {
            assert!(!is_invalid_ip_address(valid), "{}", valid);
        }
        for invalid in ["01.2.3.4", "1.2.3.256", "1.2.3.4/33", "1:2:3:4:5:6:7:8:9", "1::2::3", ":1:2::3", "1:2:3:4:5:6:7::8:9", "fe80::1%", "12345::1"] {
            assert!(is_invalid_ip_address(invalid), "{}", invalid);
        }
    }

    #[test]
    fn checks_mac_addresses_uuids_and_dea_numbers() {
        assert!(!is_invalid_mac_address("00:1A:2B:3C:4D:5E"));
        assert!(is_invalid_mac_address("ff:ff:ff:ff:ff:ff"));
        assert!(!is_invalid_uuid("123e4567-e89b-42d3-a456-426614174000"));
        assert!(is_invalid_uuid("123e4567-e89b-02d3-a456-426614174000"));
        assert!(is_invalid_uuid("123e4567-e89b-42d3-c456-426614174000"));
        assert!(is_invalid_uuid("00000000-0000-0000-0000-000000000000"));
        assert!(is_valid_dea_number("AB1234563"));
        assert!(!is_valid_dea_number("AB1234564"));
    }
}
