use checksums::{decode_base58, is_valid_bech32};
use crypto::sha2::{Digest, Sha256};

const BASE58CHECK_CHECKSUM_LENGTH: usize = 4;

pub fn is_valid_address(text: &str) -> bool {
    if text.starts_with('1') || text.starts_with('3') {
        return is_valid_base58check(text);
    }
    if text.starts_with("bc1") {
        return is_valid_bech32(text.as_bytes());
    }
    false
}

fn is_valid_base58check(text: &str) -> bool {
    let Some(decoded) = decode_base58(text.as_bytes()) else { return false };
    if decoded.len() < BASE58CHECK_CHECKSUM_LENGTH {
        return false;
    }
    let (payload, checksum) = decoded.split_at(decoded.len() - BASE58CHECK_CHECKSUM_LENGTH);
    let digest = Sha256::digest(&Sha256::digest(payload));
    &digest[..BASE58CHECK_CHECKSUM_LENGTH] == checksum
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
