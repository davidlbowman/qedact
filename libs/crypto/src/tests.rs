use crate::aes::{Aes, AesGcm};
use crate::chacha::{keystream_block, open, seal, Poly1305};
use crate::constant_time;
use crate::hmac::{hkdf_expand, hkdf_extract, Hmac};
use crate::sha2::{Digest, Sha256, Sha384, Sha512};
use crate::wycheproof::{check_all, Verdict};

pub(crate) fn from_hex(text: &str) -> Vec<u8> {
    hex::decode(text).unwrap()
}

pub(crate) fn hex_of(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

pub(crate) fn array_from<const LENGTH: usize>(bytes: &[u8]) -> [u8; LENGTH] {
    bytes.try_into().unwrap()
}

pub(crate) fn array_from_hex<const LENGTH: usize>(text: &str) -> [u8; LENGTH] {
    array_from(&from_hex(text))
}

#[test]
fn sha256_matches_fips_180_examples() {
    assert_eq!(hex_of(&Sha256::digest(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(hex_of(&Sha256::digest(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(
        hex_of(&Sha256::digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    let million = vec![b'a'; 1_000_000];
    assert_eq!(hex_of(&Sha256::digest(&million)), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
}

#[test]
fn sha256_gives_the_same_digest_for_split_updates() {
    let million = vec![b'a'; 1_000_000];
    let mut hasher = Sha256::new();
    for chunk in million.chunks(77) {
        hasher.update(chunk);
    }
    assert_eq!(hex_of(&hasher.finish()), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
}

#[test]
fn sha384_and_sha512_match_fips_180_examples() {
    assert_eq!(hex_of(&Sha384::digest(b"abc")), "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7");
    assert_eq!(hex_of(&Sha384::digest(b"")), "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b");
    assert_eq!(
        hex_of(&Sha512::digest(b"abc")),
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
    );
}

#[test]
fn hmac_matches_rfc_4231() {
    let key = vec![0x0bu8; 20];
    assert_eq!(hex_of(&Hmac::<Sha256>::mac(&key, b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    assert_eq!(
        hex_of(&Hmac::<Sha384>::mac(&key, b"Hi There")),
        "afd03944d84895626b0825f4ab46907f15f9dadbe4101ec682aa034c7cebc59cfaea9ea9076ede7f4af152e8b2fa9cb6"
    );
    let long_key = vec![0xaau8; 131];
    assert_eq!(
        hex_of(&Hmac::<Sha256>::mac(&long_key, b"Test Using Larger Than Block-Size Key - Hash Key First")),
        "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
    );
}

#[test]
fn hkdf_matches_rfc_5869() {
    let input_key_material = vec![0x0bu8; 22];
    let salt = from_hex("000102030405060708090a0b0c");
    let info = from_hex("f0f1f2f3f4f5f6f7f8f9");
    let pseudorandom_key = hkdf_extract::<Sha256>(&salt, &input_key_material);
    assert_eq!(hex_of(&pseudorandom_key), "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5");
    let output = hkdf_expand::<Sha256>(&pseudorandom_key, &info, 42);
    assert_eq!(hex_of(&output), "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865");
    let unsalted = hkdf_extract::<Sha256>(&[], &input_key_material);
    assert_eq!(hex_of(&hkdf_expand::<Sha256>(&unsalted, &[], 42)), "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8");
}

#[test]
fn constant_time_comparisons_agree_with_equality() {
    assert!(constant_time::equal(b"abc", b"abc"));
    assert!(!constant_time::equal(b"abc", b"abd"));
    assert!(!constant_time::equal(b"abc", b"ab"));
    assert_eq!(constant_time::equal_mask(5, 5), u64::MAX);
    assert_eq!(constant_time::equal_mask(5, 6), 0);
}

#[test]
fn chacha20_keystream_matches_rfc_8439_section_2_3_2() {
    let key = array_from_hex::<32>("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
    let nonce = array_from_hex::<12>("000000090000004a00000000");
    assert_eq!(hex_of(&keystream_block(&key, 1, &nonce)[..16]), "10f1e7e4d13b5915500fdd1fa32071c4");
}

#[test]
fn chacha20_poly1305_matches_rfc_8439_section_2_8_2() {
    let key = array_from_hex::<32>("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    let nonce = array_from_hex::<12>("070000004041424344454647");
    let associated_data = from_hex("50515253c0c1c2c3c4c5c6c7");
    let plaintext = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    let sealed = seal(&key, &nonce, &associated_data, plaintext);
    assert_eq!(hex_of(&sealed[plaintext.len()..]), "1ae10b594f09e26a7e902ecbd0600691");
    assert_eq!(hex_of(&sealed[..16]), "d31a8d34648e60db7b86afbc53ef7ec2");
    assert_eq!(open(&key, &nonce, &associated_data, &sealed).unwrap(), plaintext.to_vec());
}

#[test]
fn poly1305_matches_rfc_8439_section_2_5_2() {
    let key = array_from_hex::<32>("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b");
    let mut mac = Poly1305::new(&key);
    mac.update(b"Cryptographic Forum Research Group");
    assert_eq!(hex_of(&mac.finish()), "a8061dc1305136c6c22b8baf0c0127a9");
}

fn check_aead(verdict: Verdict, scheme: &str, open_sealed: impl Fn(&[u8]) -> Option<Vec<u8>>, seal_plaintext: impl Fn() -> Vec<u8>, fields: &[Vec<u8>]) {
    let mut sealed = fields[4].clone();
    sealed.extend_from_slice(&fields[5]);
    let opened = open_sealed(&sealed);
    if verdict == Verdict::Valid {
        assert_eq!(opened.as_ref(), Some(&fields[3]), "{scheme} open");
        assert_eq!(seal_plaintext(), sealed, "{scheme} seal");
    } else {
        assert!(opened.is_none(), "{scheme} accepted a bad tag");
    }
}

#[test]
fn chacha20_poly1305_passes_wycheproof() {
    let parts = [
        include_str!("vectors/chacha20_poly1305_0.txt"),
        include_str!("vectors/chacha20_poly1305_1.txt"),
        include_str!("vectors/chacha20_poly1305_2.txt"),
    ];
    check_all(&parts, 316, |_, case| {
        let fields = &case.fields;
        let key: [u8; 32] = array_from(&fields[0]);
        let nonce: [u8; 12] = array_from(&fields[1]);
        check_aead(case.verdict, "chacha20-poly1305", |sealed| open(&key, &nonce, &fields[2], sealed), || seal(&key, &nonce, &fields[2], &fields[3]), fields);
    });
}

#[test]
fn aes_matches_fips_197() {
    let block = array_from_hex::<16>("00112233445566778899aabbccddeeff");
    let key128 = array_from_hex::<16>("000102030405060708090a0b0c0d0e0f");
    let aes128 = Aes::new(&key128);
    assert_eq!(hex_of(&aes128.encrypt_block(&block)), "69c4e0d86a7b0430d8cdb78070b4c55a");
    let key256 = array_from_hex::<32>("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
    let aes256 = Aes::new(&key256);
    assert_eq!(hex_of(&aes256.encrypt_block(&block)), "8ea2b7ca516745bfeafc49904b496089");
}

#[test]
fn aes_gcm_passes_wycheproof() {
    check_all(&vec![include_str!("vectors/aes_gcm_0.txt")], 133, |_, case| {
        let fields = &case.fields;
        let key: &[u8] = &fields[0];
        assert!(key.len() == 16 || key.len() == 24 || key.len() == 32);
        let gcm = AesGcm::new(key);
        let nonce: [u8; 12] = array_from(&fields[1]);
        check_aead(case.verdict, "aes-gcm", |sealed| gcm.open(&nonce, &fields[2], sealed), || gcm.seal(&nonce, &fields[2], &fields[3]), fields);
    });
}
