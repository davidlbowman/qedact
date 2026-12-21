//! HMAC (RFC 2104) and HKDF (RFC 5869), over any of the SHA-2 digests.

use crate::sha2::Digest;

/// HMAC with a key that is set once, for many messages.
#[derive(Clone)]
pub struct Hmac<D: Digest> {
    inner: D,
    outer: D,
}

impl<D: Digest> Hmac<D> {
    pub fn new(key: &[u8]) -> Hmac<D> {
        let mut block = vec![0u8; D::BLOCK];
        if key.len() > D::BLOCK {
            let short = D::digest(key);
            block[..short.len()].copy_from_slice(&short);
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        let mut ipad = block.clone();
        let mut opad = block;
        for i in 0..D::BLOCK {
            ipad[i] ^= 0x36;
            opad[i] ^= 0x5c;
        }
        let mut inner = D::new();
        inner.update(&ipad);
        let mut outer = D::new();
        outer.update(&opad);
        Hmac { inner, outer }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    pub fn finish(self) -> Vec<u8> {
        let Hmac { inner, mut outer } = self;
        outer.update(&inner.finish());
        outer.finish()
    }

    pub fn mac(key: &[u8], data: &[u8]) -> Vec<u8> {
        let mut h = Hmac::<D>::new(key);
        h.update(data);
        h.finish()
    }
}

/// HKDF-Extract: the pseudorandom key from a salt and input keying material.
pub fn hkdf_extract<D: Digest>(salt: &[u8], ikm: &[u8]) -> Vec<u8> {
    let zeros = vec![0u8; D::OUTPUT];
    Hmac::<D>::mac(if salt.is_empty() { &zeros } else { salt }, ikm)
}

/// HKDF-Expand: `length` bytes from a pseudorandom key and context `info`.
pub fn hkdf_expand<D: Digest>(prk: &[u8], info: &[u8], length: usize) -> Vec<u8> {
    assert!(length <= 255 * D::OUTPUT);
    let mac = Hmac::<D>::new(prk);
    let mut out = Vec::with_capacity(length);
    let mut previous: Vec<u8> = Vec::new();
    let mut counter = 1u8;
    while out.len() < length {
        let mut h = mac.clone();
        h.update(&previous);
        h.update(info);
        h.update(&[counter]);
        previous = h.finish();
        let take = (length - out.len()).min(previous.len());
        out.extend_from_slice(&previous[..take]);
        counter = counter.wrapping_add(1);
    }
    out
}
