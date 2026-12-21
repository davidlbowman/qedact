use crate::hmac::*;
use crate::sha2::*;
use crate::util::*;

fn h(s: &str) -> Vec<u8> {
    unhex(s).unwrap()
}

#[test]
fn sha256_vectors() {
    assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(
        hex(&sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    let million = vec![b'a'; 1_000_000];
    assert_eq!(hex(&sha256(&million)), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    // Split updates agree with one.
    let mut s = Sha256::new();
    for chunk in million.chunks(77) {
        s.update(chunk);
    }
    assert_eq!(hex(&s.finish()), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
}

#[test]
fn sha384_vectors() {
    assert_eq!(hex(&sha384(b"abc")), "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7");
    assert_eq!(hex(&sha384(b"")), "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b");
    assert_eq!(
        hex(&sha512(b"abc")),
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
    );
}

#[test]
fn hmac_rfc4231() {
    let key = vec![0x0bu8; 20];
    assert_eq!(hex(&Hmac::<Sha256>::mac(&key, b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    assert_eq!(
        hex(&Hmac::<Sha384>::mac(&key, b"Hi There")),
        "afd03944d84895626b0825f4ab46907f15f9dadbe4101ec682aa034c7cebc59cfaea9ea9076ede7f4af152e8b2fa9cb6"
    );
    let long = vec![0xaau8; 131];
    assert_eq!(
        hex(&Hmac::<Sha256>::mac(&long, b"Test Using Larger Than Block-Size Key - Hash Key First")),
        "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
    );
}

#[test]
fn hkdf_rfc5869() {
    let ikm = vec![0x0bu8; 22];
    let salt = h("000102030405060708090a0b0c");
    let info = h("f0f1f2f3f4f5f6f7f8f9");
    let prk = hkdf_extract::<Sha256>(&salt, &ikm);
    assert_eq!(hex(&prk), "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5");
    let okm = hkdf_expand::<Sha256>(&prk, &info, 42);
    assert_eq!(hex(&okm), "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865");
    let prk = hkdf_extract::<Sha256>(&[], &ikm);
    assert_eq!(hex(&hkdf_expand::<Sha256>(&prk, &[], 42)), "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8");
}

#[test]
fn constant_time_eq() {
    assert!(ct_eq(b"abc", b"abc"));
    assert!(!ct_eq(b"abc", b"abd"));
    assert!(!ct_eq(b"abc", b"ab"));
    assert_eq!(ct_eq_mask_u64(5, 5), u64::MAX);
    assert_eq!(ct_eq_mask_u64(5, 6), 0);
}

/// Wycheproof vectors, converted: `G` lines open a group with its fields, and `T` lines are
/// tests, with the result (`v`alid, `i`nvalid or `a`cceptable) first. `-` is empty.
pub(crate) fn groups(parts: &[&str]) -> Vec<(Vec<Vec<u8>>, Vec<String>, Vec<(char, Vec<Vec<u8>>, Vec<String>)>)> {
    let mut out: Vec<(Vec<Vec<u8>>, Vec<String>, Vec<(char, Vec<Vec<u8>>, Vec<String>)>)> = Vec::new();
    for part in parts {
        for line in part.lines() {
            let mut fields = line.split(' ');
            let kind = fields.next().unwrap();
            let rest: Vec<String> = fields.map(|f| f.to_string()).collect();
            if kind == "G" {
                let bytes = rest.iter().map(|f| field(f)).collect();
                out.push((bytes, rest, Vec::new()));
            } else {
                let result = rest[0].chars().next().unwrap();
                let bytes = rest[1..].iter().map(|f| field(f)).collect();
                out.last_mut().unwrap().2.push((result, bytes, rest[1..].to_vec()));
            }
        }
    }
    out
}

fn field(f: &str) -> Vec<u8> {
    if f == "-" {
        Vec::new()
    } else {
        unhex(f).unwrap_or_default()
    }
}

#[test]
fn chacha20_rfc8439() {
    use crate::chacha::*;
    let key: [u8; 32] = h("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f").try_into().unwrap();
    let nonce: [u8; 12] = h("000000090000004a00000000").try_into().unwrap();
    let block = chacha20_block(&key, 1, &nonce);
    assert_eq!(hex(&block[..16]), "10f1e7e4d13b5915500fdd1fa32071c4");
    // 2.8.2: the AEAD.
    let key: [u8; 32] = h("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f").try_into().unwrap();
    let nonce: [u8; 12] = h("070000004041424344454647").try_into().unwrap();
    let aad = h("50515253c0c1c2c3c4c5c6c7");
    let text = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    let sealed = seal(&key, &nonce, &aad, text);
    assert_eq!(hex(&sealed[text.len()..]), "1ae10b594f09e26a7e902ecbd0600691");
    assert_eq!(hex(&sealed[..16]), "d31a8d34648e60db7b86afbc53ef7ec2");
    assert_eq!(open(&key, &nonce, &aad, &sealed).unwrap(), text.to_vec());
    // 2.5.2: Poly1305 alone.
    let key: [u8; 32] = h("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b").try_into().unwrap();
    let mut p = Poly1305::new(&key);
    p.update(b"Cryptographic Forum Research Group");
    assert_eq!(hex(&p.finish()), "a8061dc1305136c6c22b8baf0c0127a9");
}

#[test]
fn chacha20_poly1305_wycheproof() {
    use crate::chacha::*;
    let parts = [
        include_str!("vectors/chacha20_poly1305_0.txt"),
        include_str!("vectors/chacha20_poly1305_1.txt"),
        include_str!("vectors/chacha20_poly1305_2.txt"),
    ];
    let mut count = 0;
    for (_, _, tests) in groups(&parts) {
        for (result, f, _) in tests {
            let key: [u8; 32] = f[0].clone().try_into().unwrap();
            let nonce: [u8; 12] = f[1].clone().try_into().unwrap();
            let mut sealed = f[4].clone();
            sealed.extend_from_slice(&f[5]);
            let opened = open(&key, &nonce, &f[2], &sealed);
            if result == 'v' {
                assert_eq!(opened.as_ref(), Some(&f[3]), "chacha20-poly1305 open");
                assert_eq!(seal(&key, &nonce, &f[2], &f[3]), sealed, "chacha20-poly1305 seal");
            } else {
                assert!(opened.is_none(), "chacha20-poly1305 accepted a bad tag");
            }
            count += 1;
        }
    }
    assert_eq!(count, 316);
}

#[test]
fn aes_fips197() {
    use crate::aes::*;
    let a = Aes::new(&h("000102030405060708090a0b0c0d0e0f"));
    let block: [u8; 16] = h("00112233445566778899aabbccddeeff").try_into().unwrap();
    assert_eq!(hex(&a.encrypt_block(&block)), "69c4e0d86a7b0430d8cdb78070b4c55a");
    let a = Aes::new(&h("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"));
    assert_eq!(hex(&a.encrypt_block(&block)), "8ea2b7ca516745bfeafc49904b496089");
}

#[test]
fn aes_gcm_wycheproof() {
    use crate::aes::*;
    let parts = [include_str!("vectors/aes_gcm_0.txt")];
    let mut count = 0;
    for (_, _, tests) in groups(&parts) {
        for (result, f, _) in tests {
            let gcm = AesGcm::new(&f[0]);
            let nonce: [u8; 12] = f[1].clone().try_into().unwrap();
            let mut sealed = f[4].clone();
            sealed.extend_from_slice(&f[5]);
            let opened = gcm.open(&nonce, &f[2], &sealed);
            if result == 'v' {
                assert_eq!(opened.as_ref(), Some(&f[3]), "aes-gcm open");
                assert_eq!(gcm.seal(&nonce, &f[2], &f[3]), sealed, "aes-gcm seal");
            } else {
                assert!(opened.is_none(), "aes-gcm accepted a bad tag");
            }
            count += 1;
        }
    }
    assert_eq!(count, 133);
}
