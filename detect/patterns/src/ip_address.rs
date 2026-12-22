pub fn is_invalid(text: &str) -> bool {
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
    fn checks_ip_addresses_as_pythons_ipaddress_does() {
        for valid in ["1.2.3.4", "10.0.0.1/8", "::", "::1", "fe80::1%eth0", "2001:db8::8a2e:370:7334", "::ffff:1.2.3.4", "1:2:3:4:5:6:7:8", "1::/64"] {
            assert!(!is_invalid(valid), "{}", valid);
        }
        for invalid in ["01.2.3.4", "1.2.3.256", "1.2.3.4/33", "1:2:3:4:5:6:7:8:9", "1::2::3", ":1:2::3", "1:2:3:4:5:6:7::8:9", "fe80::1%", "12345::1"] {
            assert!(is_invalid(invalid), "{}", invalid);
        }
    }
}
