//! The checks that Presidio's recognizers run on a match, ported one for one.

/// The text without the characters in `drop`: Presidio's `sanitize_value` with its usual
/// replacement pairs, `-` and ` `.
pub fn without(text: &str, drop: &[char]) -> String {
    text.chars().filter(|c| !drop.contains(c)).collect()
}

/// `CreditCardRecognizer.validate_result`: the Luhn checksum.
pub fn luhn(text: &str) -> bool {
    let digits = without(text, &['-', ' ']);
    let mut sum = 0u32;
    for (i, c) in digits.chars().rev().enumerate() {
        let Some(d) = c.to_digit(10) else { return false };
        sum += if i % 2 == 1 {
            let twice = d * 2;
            twice / 10 + twice % 10
        } else {
            d
        };
    }
    sum % 10 == 0
}

/// `UsSsnRecognizer.invalidate_result`.
pub fn ssn_invalid(text: &str) -> bool {
    let mut delimiters: Vec<char> = Vec::new();
    for c in text.chars() {
        if (c == '.' || c == '-' || c == ' ') && !delimiters.contains(&c) {
            delimiters.push(c);
        }
    }
    if delimiters.len() > 1 {
        return true;
    }
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    let d = digits.as_bytes();
    if d.is_empty() || d.iter().all(|&c| c == d[0]) {
        return true;
    }
    if d.get(3..5) == Some(b"00".as_slice()) || d.get(5..) == Some(b"0000".as_slice()) {
        return true;
    }
    if d.get(..3) == Some(b"000".as_slice()) || d.get(..3) == Some(b"666".as_slice()) {
        return true;
    }
    matches!(digits.as_str(), "123456789" | "987654320" | "078051120")
}

/// `MacAddressRecognizer.invalidate_result`: twelve hex digits, and not all `F` or all `0`.
pub fn mac_invalid(text: &str) -> bool {
    let cleaned = without(text, &[':', '-', '.']).to_ascii_uppercase();
    if cleaned.len() != 12 || !cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
        return true;
    }
    cleaned == "FFFFFFFFFFFF" || cleaned == "000000000000"
}

/// `UuidRecognizer.invalidate_result`: an RFC 9562 version and variant, and not the nil UUID.
pub fn uuid_invalid(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower == "00000000-0000-0000-0000-000000000000" {
        return true;
    }
    let groups: Vec<&str> = lower.split('-').collect();
    if groups.len() != 5 || groups.iter().any(|g| g.is_empty()) {
        return true;
    }
    let version = groups[2].as_bytes()[0];
    let variant = groups[3].as_bytes()[0];
    !(b'1'..=b'8').contains(&version) || !matches!(variant, b'8' | b'9' | b'a' | b'b')
}

/// `MedicalLicenseRecognizer.validate_result`: the DEA number's check digit.
pub fn dea_valid(text: &str) -> bool {
    let sanitized = without(text, &['-', ' ']);
    let digits: Option<Vec<u32>> = sanitized.chars().skip(2).map(|c| c.to_digit(10)).collect();
    let Some(mut digits) = digits else { return false };
    let Some(check) = digits.pop() else { return false };
    let n = digits.len();
    let mut twice = 0;
    let mut once = 0;
    for (i, d) in digits.iter().enumerate() {
        // Counting from the end: the last digit is doubled, the one before it is not, and so on.
        if (n - 1 - i) % 2 == 0 {
            twice += d;
        } else {
            once += d;
        }
    }
    (2 * twice + once) % 10 == check % 10
}

/// `IpRecognizer.invalidate_result`: what Python's `ipaddress.ip_interface` refuses.
pub fn ip_invalid(text: &str) -> bool {
    !(ipv4_interface(text) || ipv6_interface(text))
}

fn ipv4_interface(text: &str) -> bool {
    let parts: Vec<&str> = text.split('/').collect();
    match parts.as_slice() {
        [address] => ipv4_address(address),
        [address, prefix] => ipv4_address(address) && prefix_at_most(prefix, 32),
        _ => false,
    }
}

fn ipv6_interface(text: &str) -> bool {
    let parts: Vec<&str> = text.split('/').collect();
    match parts.as_slice() {
        [address] => ipv6_address(address),
        [address, prefix] => ipv6_address(address) && prefix_at_most(prefix, 128),
        _ => false,
    }
}

/// A prefix length in digits. Python also takes a netmask here, which the patterns never match.
fn prefix_at_most(prefix: &str, max: u32) -> bool {
    !prefix.is_empty()
        && prefix.bytes().all(|b| b.is_ascii_digit())
        && prefix.parse::<u32>().map(|p| p <= max).unwrap_or(false)
}

/// Four decimal octets, without leading zeros.
fn ipv4_address(text: &str) -> bool {
    let octets: Vec<&str> = text.split('.').collect();
    octets.len() == 4
        && octets.iter().all(|o| {
            !o.is_empty()
                && o.len() <= 3
                && o.bytes().all(|b| b.is_ascii_digit())
                && (o.len() == 1 || !o.starts_with('0'))
                && o.parse::<u32>().map(|v| v <= 255).unwrap_or(false)
        })
}

/// Python's `IPv6Address`: hextets, at most one `::`, a dotted IPv4 tail, and a zone after `%`.
fn ipv6_address(text: &str) -> bool {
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
        let tail = parts.pop().unwrap_or("");
        if !ipv4_address(tail) {
            return false;
        }
        // The IPv4 tail stands for two hextets.
        parts.push("0");
        parts.push("0");
    }
    if parts.len() > 9 {
        return false;
    }
    let n = parts.len();
    let mut skip = None;
    for i in 1..n - 1 {
        if parts[i].is_empty() {
            if skip.is_some() {
                return false;
            }
            skip = Some(i);
        }
    }
    let (hi, lo) = match skip {
        Some(i) => {
            let mut hi = i;
            let mut lo = n - i - 1;
            if parts[0].is_empty() {
                hi -= 1;
                if hi > 0 {
                    return false;
                }
            }
            if parts[n - 1].is_empty() {
                lo -= 1;
                if lo > 0 {
                    return false;
                }
            }
            if hi + lo > 7 {
                return false;
            }
            (hi, lo)
        }
        None => {
            if n != 8 || parts[0].is_empty() || parts[n - 1].is_empty() {
                return false;
            }
            (n, 0)
        }
    };
    let hextet = |h: &&str| !h.is_empty() && h.len() <= 4 && h.bytes().all(|b| b.is_ascii_hexdigit());
    parts[..hi].iter().all(hextet) && parts[n - lo..].iter().all(hextet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_card_numbers() {
        assert!(luhn("4111 1111 1111 1111"));
        assert!(luhn("5500-0000-0000-0004"));
        assert!(!luhn("4111 1111 1111 1112"));
    }

    #[test]
    fn checks_ssns() {
        assert!(!ssn_invalid("536-90-4399"));
        assert!(ssn_invalid("536-90.4399"));
        assert!(ssn_invalid("000-12-3456"));
        assert!(ssn_invalid("666-12-3456"));
        assert!(ssn_invalid("536-00-4399"));
        assert!(ssn_invalid("536-90-0000"));
        assert!(ssn_invalid("111-11-1111"));
        assert!(ssn_invalid("123-45-6789"));
    }

    #[test]
    fn checks_ip_addresses() {
        for ok in ["1.2.3.4", "10.0.0.1/8", "::", "::1", "fe80::1%eth0", "2001:db8::8a2e:370:7334", "::ffff:1.2.3.4", "1:2:3:4:5:6:7:8", "1::/64"] {
            assert!(!ip_invalid(ok), "{}", ok);
        }
        for bad in ["01.2.3.4", "1.2.3.256", "1.2.3.4/33", "1:2:3:4:5:6:7:8:9", "1::2::3", ":1:2::3", "1:2:3:4:5:6:7::8:9", "fe80::1%", "12345::1"] {
            assert!(ip_invalid(bad), "{}", bad);
        }
    }

    #[test]
    fn checks_macs_uuids_and_dea_numbers() {
        assert!(!mac_invalid("00:1A:2B:3C:4D:5E"));
        assert!(mac_invalid("ff:ff:ff:ff:ff:ff"));
        assert!(!uuid_invalid("123e4567-e89b-42d3-a456-426614174000"));
        assert!(uuid_invalid("123e4567-e89b-02d3-a456-426614174000"));
        assert!(uuid_invalid("123e4567-e89b-42d3-c456-426614174000"));
        assert!(uuid_invalid("00000000-0000-0000-0000-000000000000"));
        assert!(dea_valid("AB1234563"));
        assert!(!dea_valid("AB1234564"));
    }
}
