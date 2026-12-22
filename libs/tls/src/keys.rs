use crate::der::{self, DerReader};
use crate::error::Error;
use crate::pem;
use crypto::curve25519::{ed25519_verify, Ed25519Key};
use crypto::ec::{self, Curve, P256Key};
use crypto::sha2::Hash;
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

pub const ECDSA_P256_SHA256: u16 = 0x0403;
pub const ECDSA_P384_SHA384: u16 = 0x0503;
pub const RSA_PSS_RSAE_SHA256: u16 = 0x0804;
pub const RSA_PSS_RSAE_SHA384: u16 = 0x0805;
pub const RSA_PSS_RSAE_SHA512: u16 = 0x0806;
pub const ED25519: u16 = 0x0807;
pub const RSA_PKCS1_SHA256: u16 = 0x0401;
pub const RSA_PKCS1_SHA384: u16 = 0x0501;
pub const RSA_PKCS1_SHA512: u16 = 0x0601;

pub const CERTIFICATE_VERIFY_SCHEMES: &[u16] = &[ECDSA_P256_SHA256, ECDSA_P384_SHA384, ED25519, RSA_PSS_RSAE_SHA256, RSA_PSS_RSAE_SHA384, RSA_PSS_RSAE_SHA512];

pub const OFFERED_SIGNATURE_SCHEMES: &[u16] = &[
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

const MINIMUM_RSA_BITS: usize = 2048;
const DEFAULT_PSS_SALT_LENGTH: usize = 20;
const MAX_PSS_SALT_LENGTH: u64 = 1024;
const ED25519_KEY_LENGTH: usize = 32;
const P256_SCALAR_LENGTH: usize = 32;

const DIGESTS: [(&[u8], Hash); 3] = [(OID_SHA256, Hash::Sha256), (OID_SHA384, Hash::Sha384), (OID_SHA512, Hash::Sha512)];

fn digest_of_oid(oid: &[u8]) -> Option<Hash> {
    DIGESTS.iter().find(|(digest_oid, _)| *digest_oid == oid).map(|(_, hash)| *hash)
}

enum CertificateSignatureAlgorithm {
    RsaPkcs1(Hash),
    RsaPss,
    Ecdsa(Hash),
    Ed25519,
}

const CERTIFICATE_SIGNATURE_ALGORITHMS: [(&[u8], CertificateSignatureAlgorithm); 8] = [
    (OID_RSA_SHA256, CertificateSignatureAlgorithm::RsaPkcs1(Hash::Sha256)),
    (OID_RSA_SHA384, CertificateSignatureAlgorithm::RsaPkcs1(Hash::Sha384)),
    (OID_RSA_SHA512, CertificateSignatureAlgorithm::RsaPkcs1(Hash::Sha512)),
    (OID_RSA_PSS, CertificateSignatureAlgorithm::RsaPss),
    (OID_ECDSA_SHA256, CertificateSignatureAlgorithm::Ecdsa(Hash::Sha256)),
    (OID_ECDSA_SHA384, CertificateSignatureAlgorithm::Ecdsa(Hash::Sha384)),
    (OID_ECDSA_SHA512, CertificateSignatureAlgorithm::Ecdsa(Hash::Sha512)),
    (OID_ED25519, CertificateSignatureAlgorithm::Ed25519),
];

#[derive(Clone, Debug)]
pub enum PublicKey {
    P256(Vec<u8>),
    P384(Vec<u8>),
    Rsa(RsaPublicKey),
    Ed25519(Vec<u8>),
}

impl PublicKey {
    pub fn from_subject_public_key_info(contents: &[u8]) -> Result<PublicKey, Error> {
        let mut info = DerReader::new(contents);
        let mut algorithm = info.sequence()?;
        let key = der::octet_aligned_bit_string(info.expect(der::BIT_STRING)?)?;
        info.finish()?;
        let oid = algorithm.expect(der::OBJECT_IDENTIFIER)?;
        if oid == OID_EC_PUBLIC_KEY {
            let curve_oid = algorithm.expect(der::OBJECT_IDENTIFIER)?;
            algorithm.finish()?;
            return PublicKey::ec_point(curve_oid, key);
        }
        if oid == OID_RSA {
            algorithm.optional(der::NULL)?;
            algorithm.finish()?;
            return PublicKey::rsa(key);
        }
        if oid == OID_ED25519 {
            algorithm.finish()?;
            if key.len() != ED25519_KEY_LENGTH {
                return Err(Error::bad_certificate("bad Ed25519 key"));
            }
            return Ok(PublicKey::Ed25519(key.to_vec()));
        }
        Err(Error::bad_certificate("unsupported public key algorithm"))
    }

    fn ec_point(curve_oid: &[u8], point: &[u8]) -> Result<PublicKey, Error> {
        if curve_oid == OID_P256 {
            Curve::p256().decode(point).ok_or_else(|| Error::bad_certificate("bad P-256 point"))?;
            return Ok(PublicKey::P256(point.to_vec()));
        }
        if curve_oid == OID_P384 {
            Curve::p384().decode(point).ok_or_else(|| Error::bad_certificate("bad P-384 point"))?;
            return Ok(PublicKey::P384(point.to_vec()));
        }
        Err(Error::bad_certificate("unsupported EC curve"))
    }

    fn rsa(encoded: &[u8]) -> Result<PublicKey, Error> {
        let mut fields = DerReader::new(encoded).sequence()?;
        let modulus = der::unsigned_magnitude(fields.expect(der::INTEGER)?)?;
        let exponent = der::unsigned_magnitude(fields.expect(der::INTEGER)?)?;
        fields.finish()?;
        let key = RsaPublicKey::new(modulus, exponent).ok_or_else(|| Error::bad_certificate("unsupported RSA key"))?;
        if key.bits < MINIMUM_RSA_BITS {
            return Err(Error::bad_certificate("RSA key under 2048 bits"));
        }
        Ok(PublicKey::Rsa(key))
    }

    pub fn verifies_certificate_verify(&self, scheme: u16, message: &[u8], signature: &[u8]) -> bool {
        match (self, scheme) {
            (PublicKey::P256(point), ECDSA_P256_SHA256) => ec::ecdsa_verify_der(Curve::p256(), Hash::Sha256, point, message, signature),
            (PublicKey::P384(point), ECDSA_P384_SHA384) => ec::ecdsa_verify_der(Curve::p384(), Hash::Sha384, point, message, signature),
            (PublicKey::Ed25519(key), ED25519) => ed25519_verify(key, message, signature),
            (PublicKey::Rsa(key), RSA_PSS_RSAE_SHA256) => key.verify_pss(Hash::Sha256, message, signature, 32),
            (PublicKey::Rsa(key), RSA_PSS_RSAE_SHA384) => key.verify_pss(Hash::Sha384, message, signature, 48),
            (PublicKey::Rsa(key), RSA_PSS_RSAE_SHA512) => key.verify_pss(Hash::Sha512, message, signature, 64),
            _ => false,
        }
    }

    pub fn verify_certificate_signature(&self, algorithm_identifier: &[u8], message: &[u8], signature: &[u8]) -> Result<(), Error> {
        let mut identifier = DerReader::new(algorithm_identifier);
        let oid = identifier.expect(der::OBJECT_IDENTIFIER)?;
        let Some((_, algorithm)) = CERTIFICATE_SIGNATURE_ALGORITHMS.iter().find(|(algorithm_oid, _)| *algorithm_oid == oid) else {
            return Err(Error::bad_certificate("unsupported signature algorithm"));
        };
        let is_valid = match algorithm {
            CertificateSignatureAlgorithm::RsaPkcs1(hash) => {
                identifier.optional(der::NULL)?;
                identifier.finish()?;
                matches!(self, PublicKey::Rsa(key) if key.verify_pkcs1(*hash, message, signature))
            }
            CertificateSignatureAlgorithm::RsaPss => {
                let (hash, salt_length) = pss_parameters(identifier.expect(der::SEQUENCE)?)?;
                identifier.finish()?;
                matches!(self, PublicKey::Rsa(key) if key.verify_pss(hash, message, signature, salt_length))
            }
            CertificateSignatureAlgorithm::Ecdsa(hash) => {
                identifier.finish()?;
                match self {
                    PublicKey::P256(point) => ec::ecdsa_verify_der(Curve::p256(), *hash, point, message, signature),
                    PublicKey::P384(point) => ec::ecdsa_verify_der(Curve::p384(), *hash, point, message, signature),
                    _ => false,
                }
            }
            CertificateSignatureAlgorithm::Ed25519 => {
                identifier.finish()?;
                matches!(self, PublicKey::Ed25519(key) if ed25519_verify(key, message, signature))
            }
        };
        if is_valid {
            Ok(())
        } else {
            Err(Error::bad_certificate("bad signature"))
        }
    }

    pub fn is_public_half_of(&self, key: &SigningKey) -> bool {
        match (self, key) {
            (PublicKey::P256(point), SigningKey::EcdsaP256(private)) => *point == private.public,
            (PublicKey::Ed25519(public), SigningKey::Ed25519(private)) => public.as_slice() == private.public.as_slice(),
            _ => false,
        }
    }
}

fn pss_parameters(contents: &[u8]) -> Result<(Hash, usize), Error> {
    let mut parameters = DerReader::new(contents);
    let hash = digest_of_algorithm_identifier(der::only_element(parameters.expect(der::context_specific_constructed(0))?, der::SEQUENCE)?)?;
    let mut mask_generation = DerReader::new(der::only_element(parameters.expect(der::context_specific_constructed(1))?, der::SEQUENCE)?);
    if mask_generation.expect(der::OBJECT_IDENTIFIER)? != OID_MGF1 {
        return Err(Error::bad_certificate("unsupported PSS mask"));
    }
    let mask_hash = digest_of_algorithm_identifier(mask_generation.expect(der::SEQUENCE)?)?;
    mask_generation.finish()?;
    if mask_hash != hash {
        return Err(Error::bad_certificate("PSS mask hash differs"));
    }
    let salt_length = match parameters.optional(der::context_specific_constructed(2))? {
        Some(salt) => der::small_unsigned(der::only_element(salt, der::INTEGER)?)?,
        None => DEFAULT_PSS_SALT_LENGTH as u64,
    };
    if salt_length > MAX_PSS_SALT_LENGTH {
        return Err(Error::bad_certificate("PSS salt longer than any key allows"));
    }
    if let Some(trailer) = parameters.optional(der::context_specific_constructed(3))? {
        if der::small_unsigned(der::only_element(trailer, der::INTEGER)?)? != 1 {
            return Err(Error::bad_certificate("bad PSS trailer"));
        }
    }
    parameters.finish()?;
    Ok((hash, salt_length as usize))
}

fn digest_of_algorithm_identifier(contents: &[u8]) -> Result<Hash, Error> {
    let mut identifier = DerReader::new(contents);
    let oid = identifier.expect(der::OBJECT_IDENTIFIER)?;
    identifier.optional(der::NULL)?;
    identifier.finish()?;
    digest_of_oid(oid).ok_or_else(|| Error::bad_certificate("unsupported PSS hash"))
}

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
            SigningKey::EcdsaP256(key) => key.sign_sha256(message),
            SigningKey::Ed25519(key) => key.sign(message).to_vec(),
        }
    }

    pub fn public_bytes(&self) -> Vec<u8> {
        match self {
            SigningKey::EcdsaP256(key) => key.public.clone(),
            SigningKey::Ed25519(key) => key.public.to_vec(),
        }
    }

    pub fn from_pem(text: &str) -> Result<SigningKey, Error> {
        for (label, contents) in pem::blocks(text)? {
            match label.as_str() {
                "PRIVATE KEY" => return SigningKey::from_pkcs8(&contents),
                "EC PRIVATE KEY" => return SigningKey::from_sec1(&contents, CurveParameter::Required),
                "RSA PRIVATE KEY" | "ENCRYPTED PRIVATE KEY" => {
                    return Err(Error::Config(format!("{label} is not supported: use an EC P-256 or Ed25519 key")));
                }
                _ => {}
            }
        }
        Err(Error::config("no private key in PEM"))
    }

    fn from_pkcs8(encoded: &[u8]) -> Result<SigningKey, Error> {
        let invalid = |error: Error| Error::Config(format!("bad PKCS #8 key: {error}"));
        let mut fields = DerReader::new(der::only_element(encoded, der::SEQUENCE).map_err(invalid)?);
        let version = der::small_unsigned(fields.expect(der::INTEGER).map_err(invalid)?).map_err(invalid)?;
        if version > 1 {
            return Err(Error::config("unknown PKCS #8 version"));
        }
        let mut algorithm = fields.sequence().map_err(invalid)?;
        let oid = algorithm.expect(der::OBJECT_IDENTIFIER).map_err(invalid)?;
        let private_key = fields.expect(der::OCTET_STRING).map_err(invalid)?;
        if oid == OID_EC_PUBLIC_KEY {
            if algorithm.expect(der::OBJECT_IDENTIFIER).map_err(invalid)? != OID_P256 {
                return Err(Error::config("only P-256 EC keys can sign"));
            }
            return SigningKey::from_sec1(private_key, CurveParameter::Optional);
        }
        if oid == OID_ED25519 {
            let seed = der::only_element(private_key, der::OCTET_STRING).map_err(invalid)?;
            let seed: [u8; ED25519_KEY_LENGTH] = seed.try_into().map_err(|_| Error::config("bad Ed25519 seed"))?;
            return Ok(SigningKey::Ed25519(Ed25519Key::from_seed(&seed)));
        }
        if oid == OID_RSA {
            return Err(Error::config("RSA server keys are not supported: use EC P-256 or Ed25519"));
        }
        Err(Error::config("unsupported private key algorithm"))
    }

    fn from_sec1(encoded: &[u8], curve_parameter: CurveParameter) -> Result<SigningKey, Error> {
        let invalid = |error: Error| Error::Config(format!("bad EC key: {error}"));
        let mut fields = DerReader::new(der::only_element(encoded, der::SEQUENCE).map_err(invalid)?);
        if der::small_unsigned(fields.expect(der::INTEGER).map_err(invalid)?).map_err(invalid)? != 1 {
            return Err(Error::config("bad EC key version"));
        }
        let scalar = fields.expect(der::OCTET_STRING).map_err(invalid)?;
        match fields.optional(der::context_specific_constructed(0)).map_err(invalid)? {
            Some(curve) => {
                if der::only_element(curve, der::OBJECT_IDENTIFIER).map_err(invalid)? != OID_P256 {
                    return Err(Error::config("only P-256 EC keys can sign"));
                }
            }
            None => {
                if curve_parameter == CurveParameter::Required {
                    return Err(Error::config("EC key without its curve"));
                }
            }
        }
        let mut padded = vec![0u8; P256_SCALAR_LENGTH.saturating_sub(scalar.len())];
        padded.extend_from_slice(scalar);
        let key = P256Key::from_secret(&padded).ok_or_else(|| Error::config("bad P-256 private key"))?;
        Ok(SigningKey::EcdsaP256(key))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CurveParameter {
    Required,
    Optional,
}

#[derive(Clone)]
pub struct CertifiedKey {
    pub chain: Vec<Vec<u8>>,
    pub key: SigningKey,
}

impl CertifiedKey {
    pub fn from_pem_files(chain_path: &str, key_path: &str) -> Result<CertifiedKey, Error> {
        let chain = pem::certificates(&pem::read_file(chain_path)?)?;
        if chain.is_empty() {
            return Err(Error::Config(format!("{chain_path}: no certificates")));
        }
        let key = SigningKey::from_pem(&pem::read_file(key_path)?)?;
        let leaf = crate::x509::Certificate::parse(&chain[0]).map_err(|error| Error::Config(format!("{chain_path}: {error}")))?;
        if !leaf.public_key.is_public_half_of(&key) {
            return Err(Error::Config(format!("{key_path} is not the key of {chain_path}'s first certificate")));
        }
        Ok(CertifiedKey { chain, key })
    }
}
