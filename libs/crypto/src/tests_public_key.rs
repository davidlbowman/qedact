use crate::curve25519::{ed25519_verify, x25519, x25519_base, Ed25519Key};
use crate::ec::{ecdsa_verify_der, Curve, Hash, P256Key};
use crate::rsa::RsaPublicKey;
use crate::sha2::Sha256;
use crate::wycheproof::{assert_verdict, check_all, groups, Verdict};

fn from_hex(text: &str) -> Vec<u8> {
    hex::decode(text).unwrap()
}

fn hex_of(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

fn array32(bytes: &[u8]) -> [u8; 32] {
    bytes.try_into().unwrap()
}

#[test]
fn x25519_matches_rfc_7748() {
    let scalar = array32(&from_hex("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"));
    let u = array32(&from_hex("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c"));
    assert_eq!(hex_of(&x25519(&scalar, &u)), "c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552");
    let alice = array32(&from_hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"));
    let bob = array32(&from_hex("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb"));
    assert_eq!(hex_of(&x25519_base(&alice)), "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a");
    assert_eq!(hex_of(&x25519_base(&bob)), "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
    assert_eq!(hex_of(&x25519(&alice, &x25519_base(&bob))), "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
}

#[test]
fn x25519_matches_rfc_7748_after_a_thousand_iterations() {
    let mut scalar = [0u8; 32];
    scalar[0] = 9;
    let mut u = scalar;
    for _ in 0..1000 {
        let next = x25519(&scalar, &u);
        u = scalar;
        scalar = next;
    }
    assert_eq!(hex_of(&scalar), "684cf59ba83309552800ef566f2f4d3c1c3887c49360e3875f2eb94d99532c51");
}

#[test]
fn x25519_passes_wycheproof() {
    let parts = [include_str!("vectors/x25519_0.txt"), include_str!("vectors/x25519_1.txt")];
    check_all(&parts, 518, |_, case| {
        let shared = x25519(&array32(&case.fields[1]), &array32(&case.fields[0]));
        if case.verdict != Verdict::Invalid {
            assert_eq!(hex_of(&shared), hex_of(&case.fields[2]), "x25519");
        }
    });
}

#[test]
fn ed25519_matches_rfc_8032() {
    let key = Ed25519Key::from_seed(&array32(&from_hex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")));
    assert_eq!(hex_of(&key.public), "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    let signature = key.sign(b"");
    assert_eq!(
        hex_of(&signature),
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    );
    assert!(ed25519_verify(&key.public, b"", &signature));
    let key = Ed25519Key::from_seed(&array32(&from_hex("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")));
    let signature = key.sign(&[0x72]);
    assert_eq!(
        hex_of(&signature),
        "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"
    );
    assert!(!ed25519_verify(&key.public, &[0x73], &signature));
}

#[test]
fn ed25519_passes_wycheproof() {
    check_all(&vec![include_str!("vectors/ed25519_0.txt")], 210, |group, case| {
        assert_verdict(case.verdict, ed25519_verify(&group.fields[0], &case.fields[0], &case.fields[1]), "ed25519");
    });
}

fn fit_to_size(big_endian: &[u8], size: usize) -> Vec<u8> {
    let mut start = 0;
    while big_endian.len() - start > size && big_endian[start] == 0 {
        start += 1;
    }
    let mut fitted = vec![0u8; size.saturating_sub(big_endian.len() - start)];
    fitted.extend_from_slice(&big_endian[start..]);
    fitted
}

#[test]
fn p256_ecdh_passes_wycheproof() {
    let curve = Curve::p256();
    let parts = [include_str!("vectors/ecdh_p256_0.txt"), include_str!("vectors/ecdh_p256_1.txt")];
    check_all(&parts, 355, |_, case| {
        let shared = curve.ecdh(&fit_to_size(&case.fields[1], 32), &case.fields[0]);
        match case.verdict {
            Verdict::Valid => assert_eq!(shared.map(|secret| hex_of(&secret)), Some(hex_of(&case.fields[2])), "p256 ecdh"),
            Verdict::Invalid => assert!(shared.is_none(), "p256 ecdh accepted a bad point"),
            Verdict::Acceptable => {
                if let Some(secret) = shared {
                    assert_eq!(hex_of(&secret), hex_of(&case.fields[2]));
                }
            }
        }
    });
}

fn check_ecdsa(curve: &Curve, hash: Hash, parts: &[&str], expected_cases: usize) {
    check_all(parts, expected_cases, |group, case| {
        assert_verdict(case.verdict, ecdsa_verify_der(curve, hash, &group.fields[0], &case.fields[0], &case.fields[1]), "ecdsa");
    });
}

#[test]
fn ecdsa_p256_passes_wycheproof() {
    check_ecdsa(Curve::p256(), Hash::Sha256, &vec![include_str!("vectors/ecdsa_p256_sha256_0.txt"), include_str!("vectors/ecdsa_p256_sha256_1.txt")], 484);
}

#[test]
fn ecdsa_p384_passes_wycheproof() {
    check_ecdsa(
        Curve::p384(),
        Hash::Sha384,
        &vec![
            include_str!("vectors/ecdsa_p384_sha384_0.txt"),
            include_str!("vectors/ecdsa_p384_sha384_1.txt"),
            include_str!("vectors/ecdsa_p384_sha384_2.txt"),
        ],
        504,
    );
    check_ecdsa(
        Curve::p384(),
        Hash::Sha256,
        &vec![
            include_str!("vectors/ecdsa_p384_sha256_0.txt"),
            include_str!("vectors/ecdsa_p384_sha256_1.txt"),
            include_str!("vectors/ecdsa_p384_sha256_2.txt"),
        ],
        472,
    );
}

#[test]
fn ecdsa_p256_signing_matches_rfc_6979() {
    let curve = Curve::p256();
    let secret = from_hex("c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721");
    let key = P256Key::from_secret(&secret).unwrap();
    assert_eq!(
        hex_of(&key.public),
        "0460fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb67903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299"
    );
    let (r, s) = curve.ecdsa_sign::<Sha256>(&secret, &Hash::Sha256.digest(b"sample")).unwrap();
    assert_eq!(hex_of(&r), "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716");
    assert_eq!(hex_of(&s), "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8");
    let (r, s) = curve.ecdsa_sign::<Sha256>(&secret, &Hash::Sha256.digest(b"test")).unwrap();
    assert_eq!(hex_of(&r), "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367");
    assert_eq!(hex_of(&s), "019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083");
    let signature = key.sign_sha256(b"sample");
    assert!(ecdsa_verify_der(curve, Hash::Sha256, &key.public, b"sample", &signature));
    assert!(!ecdsa_verify_der(curve, Hash::Sha256, &key.public, b"samplf", &signature));
}

#[derive(Clone, Copy)]
enum RsaPadding {
    Pkcs1,
    Pss,
}

fn check_rsa(hash: Hash, padding: RsaPadding, parts: &[&str], expected_cases: usize) {
    let mut cases = 0;
    for group in groups(parts) {
        let key = RsaPublicKey::new(&group.fields[0], &group.fields[1]);
        for case in &group.cases {
            let accepted = match (&key, padding) {
                (None, _) => false,
                (Some(key), RsaPadding::Pkcs1) => key.verify_pkcs1(hash, &case.fields[0], &case.fields[1]),
                (Some(key), RsaPadding::Pss) => key.verify_pss(hash, &case.fields[0], &case.fields[1], hash.output_size()),
            };
            assert_verdict(case.verdict, accepted, "rsa");
            cases += 1;
        }
    }
    assert_eq!(cases, expected_cases);
}

#[test]
fn rsa_pkcs1_passes_wycheproof() {
    check_rsa(
        Hash::Sha256,
        RsaPadding::Pkcs1,
        &vec![
            include_str!("vectors/rsa_pkcs1_2048_sha256_0.txt"),
            include_str!("vectors/rsa_pkcs1_2048_sha256_1.txt"),
            include_str!("vectors/rsa_pkcs1_2048_sha256_2.txt"),
        ],
        259,
    );
    check_rsa(
        Hash::Sha384,
        RsaPadding::Pkcs1,
        &vec![
            include_str!("vectors/rsa_pkcs1_2048_sha384_0.txt"),
            include_str!("vectors/rsa_pkcs1_2048_sha384_1.txt"),
            include_str!("vectors/rsa_pkcs1_2048_sha384_2.txt"),
        ],
        258,
    );
    check_rsa(
        Hash::Sha384,
        RsaPadding::Pkcs1,
        &vec![
            include_str!("vectors/rsa_pkcs1_3072_sha384_0.txt"),
            include_str!("vectors/rsa_pkcs1_3072_sha384_1.txt"),
            include_str!("vectors/rsa_pkcs1_3072_sha384_2.txt"),
            include_str!("vectors/rsa_pkcs1_3072_sha384_3.txt"),
        ],
        259,
    );
    check_rsa(
        Hash::Sha512,
        RsaPadding::Pkcs1,
        &vec![
            include_str!("vectors/rsa_pkcs1_4096_sha512_0.txt"),
            include_str!("vectors/rsa_pkcs1_4096_sha512_1.txt"),
            include_str!("vectors/rsa_pkcs1_4096_sha512_2.txt"),
            include_str!("vectors/rsa_pkcs1_4096_sha512_3.txt"),
            include_str!("vectors/rsa_pkcs1_4096_sha512_4.txt"),
        ],
        259,
    );
}

#[test]
fn rsa_pss_passes_wycheproof() {
    check_rsa(Hash::Sha256, RsaPadding::Pss, &vec![include_str!("vectors/rsa_pss_2048_sha256_0.txt")], 108);
    check_rsa(
        Hash::Sha384,
        RsaPadding::Pss,
        &vec![include_str!("vectors/rsa_pss_2048_sha384_0.txt"), include_str!("vectors/rsa_pss_2048_sha384_1.txt")],
        141,
    );
    check_rsa(
        Hash::Sha256,
        RsaPadding::Pss,
        &vec![include_str!("vectors/rsa_pss_3072_sha256_0.txt"), include_str!("vectors/rsa_pss_3072_sha256_1.txt")],
        108,
    );
    check_rsa(
        Hash::Sha512,
        RsaPadding::Pss,
        &vec![
            include_str!("vectors/rsa_pss_4096_sha512_0.txt"),
            include_str!("vectors/rsa_pss_4096_sha512_1.txt"),
            include_str!("vectors/rsa_pss_4096_sha512_2.txt"),
            include_str!("vectors/rsa_pss_4096_sha512_3.txt"),
        ],
        179,
    );
}

#[test]
fn random_bytes_come_in_the_requested_length_and_differ() {
    let first = crate::rng::random_bytes(48);
    let second = crate::rng::random_bytes(48);
    assert_ne!(first, second);
    assert_eq!(first.len(), 48);
}
