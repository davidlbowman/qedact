use crypto::sha2::{Digest, Sha256};

const BASE58_ALPHABET: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const BASE58CHECK_CHECKSUM_LENGTH: usize = 4;
const BECH32_ALPHABET: &[u8] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const BECH32_CONSTANT: u32 = 1;
const BECH32M_CONSTANT: u32 = 0x2BC8_30A3;
const BECH32_GENERATOR: [u32; 5] = [0x3B6A_57B2, 0x2650_8E6D, 0x1EA1_19FA, 0x3D42_33DD, 0x2A14_62B3];
const BECH32_MAX_LENGTH: usize = 90;
const BECH32_CHECKSUM_LENGTH: usize = 6;

pub fn is_valid_address(text: &str) -> bool {
    if text.starts_with('1') || text.starts_with('3') {
        return is_valid_base58check(text);
    }
    if text.starts_with("bc1") {
        return is_valid_bech32(text);
    }
    false
}

fn is_valid_base58check(text: &str) -> bool {
    let Some(decoded) = decode_base58(text) else { return false };
    if decoded.len() < BASE58CHECK_CHECKSUM_LENGTH {
        return false;
    }
    let (payload, checksum) = decoded.split_at(decoded.len() - BASE58CHECK_CHECKSUM_LENGTH);
    let digest = Sha256::digest(&Sha256::digest(payload));
    &digest[..BASE58CHECK_CHECKSUM_LENGTH] == checksum
}

fn decode_base58(text: &str) -> Option<Vec<u8>> {
    let characters = text.as_bytes();
    let leading_zeros = characters.iter().take_while(|&&character| character == b'1').count();
    let mut number: Vec<u8> = Vec::new();
    for &character in &characters[leading_zeros..] {
        let digit = BASE58_ALPHABET.iter().position(|&known| known == character)?;
        let mut carry = digit as u32;
        for byte in number.iter_mut().rev() {
            let value = (*byte as u32) * 58 + carry;
            *byte = (value & 0xFF) as u8;
            carry = value >> 8;
        }
        while carry > 0 {
            number.insert(0, (carry & 0xFF) as u8);
            carry >>= 8;
        }
    }
    let mut decoded = vec![0u8; leading_zeros];
    decoded.extend(number);
    Some(decoded)
}

fn bech32_checksum(values: &[u32]) -> u32 {
    let mut checksum: u32 = 1;
    for &value in values {
        let top = checksum >> 25;
        checksum = ((checksum & 0x1FF_FFFF) << 5) ^ value;
        for (bit, generator) in BECH32_GENERATOR.iter().enumerate() {
            if (top >> bit) & 1 == 1 {
                checksum ^= generator;
            }
        }
    }
    checksum
}

fn is_valid_bech32(text: &str) -> bool {
    if text.bytes().any(|byte| !(33..=126).contains(&byte)) {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let has_mixed_case = lower != text && text.to_ascii_uppercase() != text;
    if has_mixed_case {
        return false;
    }
    let characters = lower.as_bytes();
    let Some(separator) = characters.iter().rposition(|&character| character == b'1') else { return false };
    let human_readable_part = &characters[..separator];
    let data_part = &characters[separator + 1..];
    if human_readable_part.is_empty() || data_part.len() < BECH32_CHECKSUM_LENGTH || characters.len() > BECH32_MAX_LENGTH {
        return false;
    }
    let mut values: Vec<u32> = human_readable_part.iter().map(|&character| (character >> 5) as u32).collect();
    values.push(0);
    values.extend(human_readable_part.iter().map(|&character| (character & 31) as u32));
    for &character in data_part {
        let Some(value) = BECH32_ALPHABET.iter().position(|&known| known == character) else { return false };
        values.push(value as u32);
    }
    let checksum = bech32_checksum(&values);
    checksum == BECH32_CONSTANT || checksum == BECH32M_CONSTANT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_and_refuses_corrupted_addresses() {
        assert!(is_valid_address("1A1zP1eP5QGefi2DMPTfTL5SLmv7DivfNa"));
        assert!(is_valid_address("3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy"));
        assert!(is_valid_address("bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq"));
        assert!(is_valid_address("bc1p5d7rjq7g6rdk2yhzks9smlaqtedr4dekq08ge8ztwac72sfr9rusxg3297"));
        assert!(!is_valid_address("1A1zP1eP5QGefi2DMPTfTL5SLmv7DivfNb"));
        assert!(!is_valid_address("bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdr"));
        assert!(!is_valid_address("10Oz"));
    }
}
