use crate::sha2::{Digest, Hash, Sha256, Sha384, Sha512};

const INNER_PAD: u8 = 0x36;
const OUTER_PAD: u8 = 0x5c;

#[derive(Clone)]
pub struct Hmac<D: Digest> {
    inner: D,
    outer: D,
}

impl<D: Digest> Hmac<D> {
    pub fn new(key: &[u8]) -> Hmac<D> {
        let mut block = vec![0u8; D::BLOCK_SIZE];
        if key.len() > D::BLOCK_SIZE {
            let hashed_key = D::digest(key);
            block[..hashed_key.len()].copy_from_slice(&hashed_key);
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        let mut inner = D::new();
        inner.update(&block.iter().map(|byte| byte ^ INNER_PAD).collect::<Vec<u8>>());
        let mut outer = D::new();
        outer.update(&block.iter().map(|byte| byte ^ OUTER_PAD).collect::<Vec<u8>>());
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
        Hmac::<D>::mac_parts(key, &[data])
    }

    pub fn mac_parts(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
        let mut hmac = Hmac::<D>::new(key);
        for part in parts {
            hmac.update(part);
        }
        hmac.finish()
    }
}

pub fn hkdf_extract<D: Digest>(salt: &[u8], input_key_material: &[u8]) -> Vec<u8> {
    let zeros = vec![0u8; D::OUTPUT_SIZE];
    Hmac::<D>::mac(if salt.is_empty() { &zeros } else { salt }, input_key_material)
}

pub fn hkdf_expand<D: Digest>(pseudorandom_key: &[u8], info: &[u8], length: usize) -> Vec<u8> {
    assert!(length <= 255 * D::OUTPUT_SIZE);
    let keyed = Hmac::<D>::new(pseudorandom_key);
    let mut output = Vec::with_capacity(length);
    let mut previous: Vec<u8> = Vec::new();
    let mut counter = 1u8;
    while output.len() < length {
        let mut block = keyed.clone();
        block.update(&previous);
        block.update(info);
        block.update(&[counter]);
        previous = block.finish();
        let take = (length - output.len()).min(previous.len());
        output.extend_from_slice(&previous[..take]);
        counter = counter.wrapping_add(1);
    }
    output
}

impl Hash {
    pub fn mac(self, key: &[u8], data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha256 => Hmac::<Sha256>::mac(key, data),
            Hash::Sha384 => Hmac::<Sha384>::mac(key, data),
            Hash::Sha512 => Hmac::<Sha512>::mac(key, data),
        }
    }

    pub fn hkdf_extract(self, salt: &[u8], input_key_material: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha256 => hkdf_extract::<Sha256>(salt, input_key_material),
            Hash::Sha384 => hkdf_extract::<Sha384>(salt, input_key_material),
            Hash::Sha512 => hkdf_extract::<Sha512>(salt, input_key_material),
        }
    }

    pub fn hkdf_expand(self, pseudorandom_key: &[u8], info: &[u8], length: usize) -> Vec<u8> {
        match self {
            Hash::Sha256 => hkdf_expand::<Sha256>(pseudorandom_key, info, length),
            Hash::Sha384 => hkdf_expand::<Sha384>(pseudorandom_key, info, length),
            Hash::Sha512 => hkdf_expand::<Sha512>(pseudorandom_key, info, length),
        }
    }
}
