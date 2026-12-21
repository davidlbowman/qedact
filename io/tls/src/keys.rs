//! Public keys and signatures, as X.509 and TLS 1.3 name them, and private keys from PKCS #8
//! or SEC1.

use crate::der::{self, Der};
use crate::error::Error;
use crypto::curve25519::{ed25519_verify, Ed25519Key};
use crypto::ec::{self, Curve, Hash, P256Key};
use crypto::rsa::RsaPublicKey;

pub const OID_EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
pub const OID_P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
pub const OID_P384: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
pub const OID_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
pub const OID_RSA_PSS: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0a];
pub const OID_RSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b];
pub const OID_RSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0c];
pub const OID_RSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0d];
pub const OID_MGF1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x08];
pub const OID_ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
pub const OID_ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
pub const OID_ECDSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x04];
pub const OID_ED25519: &[u8] = &[0x2b, 0x65, 0x70];
pub const OID_SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
pub const OID_SHA384: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
pub const OID_SHA512: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];

/// TLS 1.3 signature schemes (RFC 8446, 4.2.3).
pub const ECDSA_P256_SHA256: u16 = 0x0403;
pub const ECDSA_P384_SHA384: u16 = 0x0503;
pub const RSA_PSS_RSAE_SHA256: u16 = 0x0804;
pub const RSA_PSS_RSAE_SHA384: u16 = 0x0805;
pub const RSA_PSS_RSAE_SHA512: u16 = 0x0806;
pub const ED25519: u16 = 0x0807;
pub const RSA_PKCS1_SHA256: u16 = 0x0401;
pub const RSA_PKCS1_SHA384: u16 = 0x0501;
pub const RSA_PKCS1_SHA512: u16 = 0x0601;

/// What we offer: these for CertificateVerify, and the PKCS #1 ones too for certificates.
pub const SCHEMES: &[u16] = &[
    ECDSA_P256_SHA256,
    ECDSA_P384_SHA384,
    ED25519,
    RSA_PSS_RSAE_SHA256,
    RSA_PSS_RSAE_SHA384,
    RSA_PSS_RSAE_SHA512,
    RSA_PKCS1_SHA256,
    RSA_PKCS1_SHA384,
    RSA_PKCS1_SHA512,
];

#[derive(Clone, Debug)]
pub enum PublicKey {
    P256(Vec<u8>),
    P384(Vec<u8>),
    Rsa(RsaPublicKey),
    Ed25519(Vec<u8>),
}

fn bad(why: &str) -> Error {
    Error::BadCertificate(why.to_string())
}

impl PublicKey {
    /// From a SubjectPublicKeyInfo's contents.
    pub fn from_spki(spki: &[u8]) -> Result<PublicKey, Error> {
        let mut d = Der::new(spki);
        let mut alg = d.sequence()?;
        let key = der::bit_string_bytes(d.expect(der::BIT_STRING)?)?;
        d.finish()?;
        let oid = alg.expect(der::OID)?;
        if oid == OID_EC_PUBLIC_KEY {
            let curve = alg.expect(der::OID)?;
            alg.finish()?;
            if curve == OID_P256 {
                Curve::p256().decode(key).ok_or_else(|| bad("bad P-256 point"))?;
                return Ok(PublicKey::P256(key.to_vec()));
            }
            if curve == OID_P384 {
                Curve::p384().decode(key).ok_or_else(|| bad("bad P-384 point"))?;
                return Ok(PublicKey::P384(key.to_vec()));
            }
            return Err(bad("unsupported EC curve"));
        }
        if oid == OID_RSA {
            let mut k = Der::new(key).sequence()?;
            let n = der::unsigned(k.expect(der::INTEGER)?)?;
            let e = der::unsigned(k.expect(der::INTEGER)?)?;
            k.finish()?;
            let key = RsaPublicKey::new(n, e).ok_or_else(|| bad("unsupported RSA key"))?;
            if key.bits < 2048 {
                return Err(bad("RSA key under 2048 bits"));
            }
            return Ok(PublicKey::Rsa(key));
        }
        if oid == OID_ED25519 {
            alg.finish()?;
            if key.len() != 32 {
                return Err(bad("bad Ed25519 key"));
            }
            return Ok(PublicKey::Ed25519(key.to_vec()));
        }
        Err(bad("unsupported public key algorithm"))
    }

    /// Checks a TLS 1.3 CertificateVerify signature. PKCS #1 v1.5 isn't allowed there.
    pub fn verify_scheme(&self, scheme: u16, message: &[u8], signature: &[u8]) -> bool {
        match (self, scheme) {
            (PublicKey::P256(q), ECDSA_P256_SHA256) => ec::ecdsa_verify_der(Curve::p256(), Hash::Sha256, q, message, signature),
            (PublicKey::P384(q), ECDSA_P384_SHA384) => ec::ecdsa_verify_der(Curve::p384(), Hash::Sha384, q, message, signature),
            (PublicKey::Ed25519(k), ED25519) => ed25519_verify(k, message, signature),
            (PublicKey::Rsa(k), RSA_PSS_RSAE_SHA256) => k.verify_pss(Hash::Sha256, message, signature, 32),
            (PublicKey::Rsa(k), RSA_PSS_RSAE_SHA384) => k.verify_pss(Hash::Sha384, message, signature, 48),
            (PublicKey::Rsa(k), RSA_PSS_RSAE_SHA512) => k.verify_pss(Hash::Sha512, message, signature, 64),
            _ => false,
        }
    }

    /// Checks a certificate's signature, by the AlgorithmIdentifier's contents.
    pub fn verify_x509(&self, algorithm: &[u8], message: &[u8], signature: &[u8]) -> Result<(), Error> {
        let mut alg = Der::new(algorithm);
        let oid = alg.expect(der::OID)?;
        let rsa_hash = if oid == OID_RSA_SHA256 {
            Some(Hash::Sha256)
        } else if oid == OID_RSA_SHA384 {
            Some(Hash::Sha384)
        } else if oid == OID_RSA_SHA512 {
            Some(Hash::Sha512)
        } else {
            None
        };
        let ok = if let Some(hash) = rsa_hash {
            // The parameters are NULL, or absent.
            alg.optional(der::NULL)?;
            alg.finish()?;
            matches!(self, PublicKey::Rsa(k) if k.verify_pkcs1(hash, message, signature))
        } else if oid == OID_RSA_PSS {
            let (hash, salt) = pss_params(alg.expect(der::SEQUENCE)?)?;
            alg.finish()?;
            matches!(self, PublicKey::Rsa(k) if k.verify_pss(hash, message, signature, salt))
        } else if oid == OID_ECDSA_SHA256 || oid == OID_ECDSA_SHA384 || oid == OID_ECDSA_SHA512 {
            alg.finish()?;
            let hash = if oid == OID_ECDSA_SHA256 {
                Hash::Sha256
            } else if oid == OID_ECDSA_SHA384 {
                Hash::Sha384
            } else {
                Hash::Sha512
            };
            match self {
                PublicKey::P256(q) => ec::ecdsa_verify_der(Curve::p256(), hash, q, message, signature),
                PublicKey::P384(q) => ec::ecdsa_verify_der(Curve::p384(), hash, q, message, signature),
                _ => false,
            }
        } else if oid == OID_ED25519 {
            alg.finish()?;
            matches!(self, PublicKey::Ed25519(k) if ed25519_verify(k, message, signature))
        } else {
            return Err(bad("unsupported signature algorithm"));
        };
        if ok {
            Ok(())
        } else {
            Err(bad("bad signature"))
        }
    }
}

/// RSASSA-PSS-params, for SHA-256, -384 or -512 with MGF1 of the same hash.
fn pss_params(params: &[u8]) -> Result<(Hash, usize), Error> {
    let mut p = Der::new(params);
    let hash_alg = p.expect(der::explicit(0))?;
    let hash = {
        let mut a = Der::new(hash_alg).sequence()?;
        let oid = a.expect(der::OID)?;
        a.optional(der::NULL)?;
        if oid == OID_SHA256 {
            Hash::Sha256
        } else if oid == OID_SHA384 {
            Hash::Sha384
        } else if oid == OID_SHA512 {
            Hash::Sha512
        } else {
            return Err(bad("unsupported PSS hash"));
        }
    };
    let mgf = p.expect(der::explicit(1))?;
    let mut m = Der::new(mgf).sequence()?;
    if m.expect(der::OID)? != OID_MGF1 {
        return Err(bad("unsupported PSS mask"));
    }
    let mut mh = m.sequence()?;
    let mgf_hash = mh.expect(der::OID)?;
    let expected: &[u8] = match hash {
        Hash::Sha256 => OID_SHA256,
        Hash::Sha384 => OID_SHA384,
        Hash::Sha512 => OID_SHA512,
    };
    if mgf_hash != expected {
        return Err(bad("PSS mask hash differs"));
    }
    let salt = match p.optional(der::explicit(2))? {
        Some(s) => der::small_unsigned(der::single(s, der::INTEGER)?)? as usize,
        None => 20,
    };
    if let Some(t) = p.optional(der::explicit(3))? {
        if der::small_unsigned(der::single(t, der::INTEGER)?)? != 1 {
            return Err(bad("bad PSS trailer"));
        }
    }
    p.finish()?;
    Ok((hash, salt))
}

/// A private key that signs CertificateVerify.
#[derive(Clone)]
pub enum SigningKey {
    EcdsaP256(P256Key),
    Ed25519(Ed25519Key),
}

impl SigningKey {
    pub fn scheme(&self) -> u16 {
        match self {
            SigningKey::EcdsaP256(_) => ECDSA_P256_SHA256,
            SigningKey::Ed25519(_) => ED25519,
        }
    }

    pub fn sign(&self, message: &[u8]) -> Vec<u8> {
        match self {
            SigningKey::EcdsaP256(k) => k.sign_sha256(message),
            SigningKey::Ed25519(k) => k.sign(message).to_vec(),
        }
    }

    /// The public key, as a certificate would carry it.
    pub fn public_bytes(&self) -> Vec<u8> {
        match self {
            SigningKey::EcdsaP256(k) => k.public.clone(),
            SigningKey::Ed25519(k) => k.public.to_vec(),
        }
    }

    /// From PEM: PKCS #8 (EC P-256 or Ed25519) or SEC1 (EC P-256).
    pub fn from_pem(text: &str) -> Result<SigningKey, Error> {
        for (label, der) in crate::pem::parse(text)? {
            if label == "PRIVATE KEY" {
                return SigningKey::from_pkcs8(&der);
            }
            if label == "EC PRIVATE KEY" {
                return SigningKey::from_sec1(&der, true);
            }
            if label == "RSA PRIVATE KEY" || label == "ENCRYPTED PRIVATE KEY" {
                return Err(Error::Config(format!("{label} is not supported: use an EC P-256 or Ed25519 key")));
            }
        }
        Err(Error::Config("no private key in PEM".to_string()))
    }

    pub fn from_pkcs8(data: &[u8]) -> Result<SigningKey, Error> {
        let cfg = |e: Error| Error::Config(format!("bad PKCS #8 key: {e}"));
        let mut d = Der::new(der::single(data, der::SEQUENCE).map_err(cfg)?);
        let version = der::small_unsigned(d.expect(der::INTEGER).map_err(cfg)?).map_err(cfg)?;
        if version > 1 {
            return Err(Error::Config("unknown PKCS #8 version".to_string()));
        }
        let mut alg = d.sequence().map_err(cfg)?;
        let oid = alg.expect(der::OID).map_err(cfg)?;
        let private = d.expect(der::OCTET_STRING).map_err(cfg)?;
        if oid == OID_EC_PUBLIC_KEY {
            if alg.expect(der::OID).map_err(cfg)? != OID_P256 {
                return Err(Error::Config("only P-256 EC keys can sign".to_string()));
            }
            return SigningKey::from_sec1(private, false);
        }
        if oid == OID_ED25519 {
            let seed = der::single(private, der::OCTET_STRING).map_err(cfg)?;
            let seed: [u8; 32] = seed.try_into().map_err(|_| Error::Config("bad Ed25519 seed".to_string()))?;
            return Ok(SigningKey::Ed25519(Ed25519Key::from_seed(&seed)));
        }
        if oid == OID_RSA {
            return Err(Error::Config("RSA server keys are not supported: use EC P-256 or Ed25519".to_string()));
        }
        Err(Error::Config("unsupported private key algorithm".to_string()))
    }

    /// SEC1's ECPrivateKey; `own_curve` says whether its curve parameter must be checked.
    pub fn from_sec1(data: &[u8], own_curve: bool) -> Result<SigningKey, Error> {
        let cfg = |e: Error| Error::Config(format!("bad EC key: {e}"));
        let mut d = Der::new(der::single(data, der::SEQUENCE).map_err(cfg)?);
        if der::small_unsigned(d.expect(der::INTEGER).map_err(cfg)?).map_err(cfg)? != 1 {
            return Err(Error::Config("bad EC key version".to_string()));
        }
        let secret = d.expect(der::OCTET_STRING).map_err(cfg)?;
        if let Some(params) = d.optional(der::explicit(0)).map_err(cfg)? {
            if der::single(params, der::OID).map_err(cfg)? != OID_P256 {
                return Err(Error::Config("only P-256 EC keys can sign".to_string()));
            }
        } else if own_curve {
            return Err(Error::Config("EC key without its curve".to_string()));
        }
        let mut padded = vec![0u8; 32usize.saturating_sub(secret.len())];
        padded.extend_from_slice(secret);
        let key = P256Key::from_secret(&padded).ok_or_else(|| Error::Config("bad P-256 private key".to_string()))?;
        Ok(SigningKey::EcdsaP256(key))
    }
}
