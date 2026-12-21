//! Public-key primitives against RFC vectors and Wycheproof.

use crate::curve25519::*;
use crate::ec::*;
use crate::rsa::*;
use crate::sha2::Sha256;
use crate::tests::groups;
use crate::util::*;

fn h(s: &str) -> Vec<u8> {
    unhex(s).unwrap()
}

fn a32(v: &[u8]) -> [u8; 32] {
    v.try_into().unwrap()
}

#[test]
fn x25519_rfc7748() {
    let k = a32(&h("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"));
    let u = a32(&h("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c"));
    assert_eq!(hex(&x25519(&k, &u)), "c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552");
    let alice = a32(&h("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"));
    let bob = a32(&h("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb"));
    assert_eq!(hex(&x25519_base(&alice)), "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a");
    assert_eq!(hex(&x25519_base(&bob)), "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
    assert_eq!(hex(&x25519(&alice, &x25519_base(&bob))), "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    // 1000 iterations of the RFC's loop.
    let mut k = [0u8; 32];
    k[0] = 9;
    let mut u = k;
    for _ in 0..1000 {
        let next = x25519(&k, &u);
        u = k;
        k = next;
    }
    assert_eq!(hex(&k), "684cf59ba83309552800ef566f2f4d3c1c3887c49360e3875f2eb94d99532c51");
}

#[test]
fn x25519_wycheproof() {
    let parts = [include_str!("vectors/x25519_0.txt"), include_str!("vectors/x25519_1.txt")];
    let mut count = 0;
    for (_, _, tests) in groups(&parts) {
        for (result, f, _) in tests {
            let out = x25519(&a32(&f[1]), &a32(&f[0]));
            if result != 'i' {
                assert_eq!(hex(&out), hex(&f[2]), "x25519");
            }
            count += 1;
        }
    }
    assert_eq!(count, 518);
}

#[test]
fn ed25519_rfc8032() {
    let key = Ed25519Key::from_seed(&a32(&h("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")));
    assert_eq!(hex(&key.public), "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    let sig = key.sign(b"");
    assert_eq!(
        hex(&sig),
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    );
    assert!(ed25519_verify(&key.public, b"", &sig));
    let key = Ed25519Key::from_seed(&a32(&h("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")));
    let sig = key.sign(&[0x72]);
    assert_eq!(
        hex(&sig),
        "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"
    );
    assert!(!ed25519_verify(&key.public, &[0x73], &sig));
}

#[test]
fn ed25519_wycheproof() {
    let parts = [include_str!("vectors/ed25519_0.txt")];
    let mut count = 0;
    for (g, _, tests) in groups(&parts) {
        for (result, f, _) in tests {
            let ok = ed25519_verify(&g[0], &f[0], &f[1]);
            match result {
                'v' => assert!(ok, "ed25519 refused a valid signature"),
                'i' => assert!(!ok, "ed25519 accepted an invalid signature"),
                _ => {}
            }
            count += 1;
        }
    }
    assert_eq!(count, 210);
}

fn strip(v: &[u8], size: usize) -> Vec<u8> {
    let mut i = 0;
    while v.len() - i > size && v[i] == 0 {
        i += 1;
    }
    let mut out = vec![0u8; size.saturating_sub(v.len() - i)];
    out.extend_from_slice(&v[i..]);
    out
}

#[test]
fn ecdh_p256_wycheproof() {
    let c = Curve::p256();
    let parts = [include_str!("vectors/ecdh_p256_0.txt"), include_str!("vectors/ecdh_p256_1.txt")];
    let mut count = 0;
    for (_, _, tests) in groups(&parts) {
        for (result, f, _) in tests {
            let secret = strip(&f[1], 32);
            let out = c.ecdh(&secret, &f[0]);
            match result {
                'v' => assert_eq!(out.map(|o| hex(&o)), Some(hex(&f[2])), "p256 ecdh"),
                'i' => assert!(out.is_none(), "p256 ecdh accepted a bad point"),
                _ => {
                    if let Some(o) = out {
                        assert_eq!(hex(&o), hex(&f[2]));
                    }
                }
            }
            count += 1;
        }
    }
    assert_eq!(count, 355);
}

fn ecdsa_suite(curve: &Curve, hash: Hash, parts: &[&str], expected: usize) {
    let mut count = 0;
    for (g, _, tests) in groups(parts) {
        for (result, f, _) in tests {
            let ok = ecdsa_verify_der(curve, hash, &g[0], &f[0], &f[1]);
            match result {
                'v' => assert!(ok, "ecdsa refused a valid signature"),
                'i' => assert!(!ok, "ecdsa accepted an invalid signature"),
                _ => {}
            }
            count += 1;
        }
    }
    assert_eq!(count, expected);
}

#[test]
fn ecdsa_p256_wycheproof() {
    ecdsa_suite(
        Curve::p256(),
        Hash::Sha256,
        &vec![include_str!("vectors/ecdsa_p256_sha256_0.txt"), include_str!("vectors/ecdsa_p256_sha256_1.txt")],
        484,
    );
}

#[test]
fn ecdsa_p384_wycheproof() {
    ecdsa_suite(
        Curve::p384(),
        Hash::Sha384,
        &vec![
            include_str!("vectors/ecdsa_p384_sha384_0.txt"),
            include_str!("vectors/ecdsa_p384_sha384_1.txt"),
            include_str!("vectors/ecdsa_p384_sha384_2.txt"),
        ],
        504,
    );
    ecdsa_suite(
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
fn ecdsa_rfc6979_p256() {
    let c = Curve::p256();
    let d = h("c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721");
    let key = P256Key::from_secret(&d).unwrap();
    assert_eq!(
        hex(&key.public),
        "0460fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb67903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299"
    );
    let (r, s) = c.ecdsa_sign::<Sha256>(&d, &Hash::Sha256.digest(b"sample")).unwrap();
    assert_eq!(hex(&r), "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716");
    assert_eq!(hex(&s), "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8");
    let (r, s) = c.ecdsa_sign::<Sha256>(&d, &Hash::Sha256.digest(b"test")).unwrap();
    assert_eq!(hex(&r), "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367");
    assert_eq!(hex(&s), "019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083");
    let sig = key.sign_sha256(b"sample");
    assert!(ecdsa_verify_der(c, Hash::Sha256, &key.public, b"sample", &sig));
    assert!(!ecdsa_verify_der(c, Hash::Sha256, &key.public, b"samplf", &sig));
}

fn rsa_suite(hash: Hash, pss: bool, parts: &[&str], expected: usize) {
    let mut count = 0;
    for (g, _, tests) in groups(parts) {
        let key = RsaPublicKey::new(&g[0], &g[1]);
        for (result, f, _) in tests {
            let ok = match &key {
                None => false,
                Some(k) => {
                    if pss {
                        k.verify_pss(hash, &f[0], &f[1], hash.len())
                    } else {
                        k.verify_pkcs1(hash, &f[0], &f[1])
                    }
                }
            };
            match result {
                'v' => assert!(ok, "rsa refused a valid signature"),
                'i' => assert!(!ok, "rsa accepted an invalid signature"),
                _ => {}
            }
            count += 1;
        }
    }
    assert_eq!(count, expected);
}

#[test]
fn rsa_pkcs1_wycheproof() {
    rsa_suite(
        Hash::Sha256,
        false,
        &vec![
            include_str!("vectors/rsa_pkcs1_2048_sha256_0.txt"),
            include_str!("vectors/rsa_pkcs1_2048_sha256_1.txt"),
            include_str!("vectors/rsa_pkcs1_2048_sha256_2.txt"),
        ],
        259,
    );
    rsa_suite(
        Hash::Sha384,
        false,
        &vec![
            include_str!("vectors/rsa_pkcs1_2048_sha384_0.txt"),
            include_str!("vectors/rsa_pkcs1_2048_sha384_1.txt"),
            include_str!("vectors/rsa_pkcs1_2048_sha384_2.txt"),
        ],
        258,
    );
    rsa_suite(
        Hash::Sha384,
        false,
        &vec![
            include_str!("vectors/rsa_pkcs1_3072_sha384_0.txt"),
            include_str!("vectors/rsa_pkcs1_3072_sha384_1.txt"),
            include_str!("vectors/rsa_pkcs1_3072_sha384_2.txt"),
            include_str!("vectors/rsa_pkcs1_3072_sha384_3.txt"),
        ],
        259,
    );
    rsa_suite(
        Hash::Sha512,
        false,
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
fn rsa_pss_wycheproof() {
    rsa_suite(Hash::Sha256, true, &vec![include_str!("vectors/rsa_pss_2048_sha256_0.txt")], 108);
    rsa_suite(
        Hash::Sha384,
        true,
        &vec![include_str!("vectors/rsa_pss_2048_sha384_0.txt"), include_str!("vectors/rsa_pss_2048_sha384_1.txt")],
        141,
    );
    rsa_suite(
        Hash::Sha256,
        true,
        &vec![include_str!("vectors/rsa_pss_3072_sha256_0.txt"), include_str!("vectors/rsa_pss_3072_sha256_1.txt")],
        108,
    );
    rsa_suite(
        Hash::Sha512,
        true,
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
fn random_bytes_differ() {
    let a = crate::rng::random_bytes(48);
    let b = crate::rng::random_bytes(48);
    assert_ne!(a, b);
    assert_eq!(a.len(), 48);
}
