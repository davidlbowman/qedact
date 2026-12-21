//! X.509 certificates (RFC 5280): what chain building and name checks need.

use crate::der::{self, Der};
use crate::error::Error;
use crate::keys::PublicKey;

const OID_BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
const OID_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];
const OID_EXT_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x25];
const OID_SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11];
const OID_NAME_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x1e];
const OID_CERTIFICATE_POLICIES: &[u8] = &[0x55, 0x1d, 0x20];
pub const OID_SERVER_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
pub const OID_CLIENT_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x02];
const OID_ANY_EKU: &[u8] = &[0x55, 0x1d, 0x25, 0x00];
const OID_COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];

/// keyUsage bits, numbered as RFC 5280 does (bit 0 is the first, most significant).
pub const KU_DIGITAL_SIGNATURE: u16 = 1 << 0;
pub const KU_KEY_CERT_SIGN: u16 = 1 << 5;

#[derive(Clone, Debug)]
pub struct Certificate {
    /// The whole certificate, DER.
    pub der: Vec<u8>,
    /// The signed part, with its header.
    pub tbs: Vec<u8>,
    /// The signature's AlgorithmIdentifier contents.
    pub signature_algorithm: Vec<u8>,
    pub signature: Vec<u8>,
    /// Issuer and subject Names, DER with their headers, compared byte for byte.
    pub issuer: Vec<u8>,
    pub subject: Vec<u8>,
    /// Unix seconds.
    pub not_before: i64,
    pub not_after: i64,
    pub public_key: PublicKey,
    /// The SubjectPublicKeyInfo, DER.
    pub spki: Vec<u8>,
    /// basicConstraints: whether a CA, and its path length limit.
    pub ca: bool,
    pub path_len: Option<u64>,
    pub key_usage: Option<u16>,
    /// extKeyUsage OIDs, if the extension is present.
    pub ext_key_usage: Option<Vec<Vec<u8>>>,
    pub dns_names: Vec<String>,
    pub ip_addresses: Vec<Vec<u8>>,
    pub has_name_constraints: bool,
    pub has_san: bool,
}

fn bad(why: &str) -> Error {
    Error::BadCertificate(why.to_string())
}

/// Days from 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// UTCTime (YYMMDDHHMMSSZ) or GeneralizedTime (YYYYMMDDHHMMSSZ), as Unix seconds.
pub fn parse_time(tag: u8, text: &[u8]) -> Result<i64, Error> {
    let digits = |s: &[u8]| -> Result<i64, Error> {
        let mut v = 0i64;
        for &c in s {
            if !c.is_ascii_digit() {
                return Err(bad("bad time"));
            }
            v = v * 10 + (c - b'0') as i64;
        }
        Ok(v)
    };
    let (year, rest) = if tag == der::UTC_TIME {
        if text.len() != 13 {
            return Err(bad("bad UTCTime"));
        }
        let yy = digits(&text[..2])?;
        (if yy < 50 { 2000 + yy } else { 1900 + yy }, &text[2..])
    } else if tag == der::GENERALIZED_TIME {
        if text.len() != 15 {
            return Err(bad("bad GeneralizedTime"));
        }
        (digits(&text[..4])?, &text[4..])
    } else {
        return Err(bad("bad time type"));
    };
    if rest[10] != b'Z' {
        return Err(bad("time not in UTC"));
    }
    let month = digits(&rest[0..2])?;
    let day = digits(&rest[2..4])?;
    let hour = digits(&rest[4..6])?;
    let minute = digits(&rest[6..8])?;
    let second = digits(&rest[8..10])?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return Err(bad("bad time fields"));
    }
    Ok(days_from_civil(year, month, day) * 86400 + hour * 3600 + minute * 60 + second)
}

impl Certificate {
    pub fn parse(data: &[u8]) -> Result<Certificate, Error> {
        let mut outer = Der::new(der::single(data, der::SEQUENCE)?);
        let (tag, tbs_contents, tbs) = outer.next_full()?;
        if tag != der::SEQUENCE {
            return Err(bad("no TBSCertificate"));
        }
        let signature_algorithm = outer.expect(der::SEQUENCE)?;
        let signature = der::bit_string_bytes(outer.expect(der::BIT_STRING)?)?;
        outer.finish()?;

        let mut t = Der::new(tbs_contents);
        let version = match t.optional(der::explicit(0))? {
            Some(v) => der::small_unsigned(der::single(v, der::INTEGER)?)?,
            None => 0,
        };
        if version > 2 {
            return Err(bad("unknown certificate version"));
        }
        t.expect(der::INTEGER)?; // serial
        let inner_alg = t.expect(der::SEQUENCE)?;
        if inner_alg != signature_algorithm {
            return Err(bad("signature algorithms differ"));
        }
        let (tag, _, issuer) = t.next_full()?;
        if tag != der::SEQUENCE {
            return Err(bad("bad issuer"));
        }
        let mut validity = t.sequence()?;
        let (tb, nb) = validity.next()?;
        let not_before = parse_time(tb, nb)?;
        let (ta, na) = validity.next()?;
        let not_after = parse_time(ta, na)?;
        validity.finish()?;
        let (tag, _, subject) = t.next_full()?;
        if tag != der::SEQUENCE {
            return Err(bad("bad subject"));
        }
        let (tag, spki_contents, spki) = t.next_full()?;
        if tag != der::SEQUENCE {
            return Err(bad("bad public key"));
        }
        let public_key = PublicKey::from_spki(spki_contents)?;
        t.optional(der::implicit(1))?; // issuerUniqueID
        t.optional(der::implicit(2))?; // subjectUniqueID
        let mut cert = Certificate {
            der: data.to_vec(),
            tbs: tbs.to_vec(),
            signature_algorithm: signature_algorithm.to_vec(),
            signature: signature.to_vec(),
            issuer: issuer.to_vec(),
            subject: subject.to_vec(),
            not_before,
            not_after,
            public_key,
            spki: spki.to_vec(),
            ca: false,
            path_len: None,
            key_usage: None,
            ext_key_usage: None,
            dns_names: Vec::new(),
            ip_addresses: Vec::new(),
            has_name_constraints: false,
            has_san: false,
        };
        if let Some(exts) = t.optional(der::explicit(3))? {
            if version != 2 {
                return Err(bad("extensions before version 3"));
            }
            let mut list = Der::new(der::single(exts, der::SEQUENCE)?);
            let mut seen: Vec<Vec<u8>> = Vec::new();
            while !list.is_empty() {
                let mut ext = list.sequence()?;
                let oid = ext.expect(der::OID)?;
                if seen.iter().any(|s| s == oid) {
                    return Err(bad("repeated extension"));
                }
                seen.push(oid.to_vec());
                let critical = match ext.optional(der::BOOLEAN)? {
                    Some(b) => b == [0xff],
                    None => false,
                };
                let value = ext.expect(der::OCTET_STRING)?;
                ext.finish()?;
                cert.extension(oid, critical, value)?;
            }
        }
        t.finish()?;
        Ok(cert)
    }

    fn extension(&mut self, oid: &[u8], critical: bool, value: &[u8]) -> Result<(), Error> {
        if oid == OID_BASIC_CONSTRAINTS {
            let mut d = Der::new(der::single(value, der::SEQUENCE)?);
            if let Some(b) = d.optional(der::BOOLEAN)? {
                self.ca = b == [0xff];
            }
            if let Some(n) = d.optional(der::INTEGER)? {
                self.path_len = Some(der::small_unsigned(n)?);
            }
            d.finish()?;
        } else if oid == OID_KEY_USAGE {
            let bits = der::single(value, der::BIT_STRING)?;
            if bits.is_empty() || bits[0] > 7 {
                return Err(bad("bad keyUsage"));
            }
            let mut v: u16 = 0;
            for (i, &b) in bits[1..].iter().take(2).enumerate() {
                for k in 0..8 {
                    if b & (0x80 >> k) != 0 {
                        v |= 1 << (i * 8 + k);
                    }
                }
            }
            self.key_usage = Some(v);
        } else if oid == OID_EXT_KEY_USAGE {
            let mut d = Der::new(der::single(value, der::SEQUENCE)?);
            let mut oids = Vec::new();
            while !d.is_empty() {
                oids.push(d.expect(der::OID)?.to_vec());
            }
            self.ext_key_usage = Some(oids);
        } else if oid == OID_SUBJECT_ALT_NAME {
            self.has_san = true;
            let mut d = Der::new(der::single(value, der::SEQUENCE)?);
            while !d.is_empty() {
                let (tag, name) = d.next()?;
                if tag == der::implicit(2) {
                    let s = std::str::from_utf8(name).map_err(|_| bad("bad dNSName"))?;
                    if !s.is_ascii() {
                        return Err(bad("bad dNSName"));
                    }
                    self.dns_names.push(s.to_ascii_lowercase());
                } else if tag == der::implicit(7) {
                    if name.len() != 4 && name.len() != 16 {
                        return Err(bad("bad iPAddress"));
                    }
                    self.ip_addresses.push(name.to_vec());
                }
            }
        } else if oid == OID_NAME_CONSTRAINTS {
            self.has_name_constraints = true;
        } else if oid == OID_CERTIFICATE_POLICIES {
            // Policies aren't processed, as most clients don't.
        } else if critical {
            return Err(bad("unknown critical extension"));
        }
        Ok(())
    }

    /// The subject's common name, for messages.
    pub fn common_name(&self) -> String {
        let Ok(mut names) = Der::new(&self.subject).sequence() else {
            return String::new();
        };
        while let Ok(set) = names.expect(der::SET) {
            let mut set = Der::new(set);
            while let Ok(mut atv) = set.sequence() {
                if atv.expect(der::OID).ok() == Some(OID_COMMON_NAME) {
                    if let Ok((_, v)) = atv.next() {
                        return String::from_utf8_lossy(v).to_string();
                    }
                }
            }
        }
        String::new()
    }

    pub fn allows_eku(&self, purpose: &[u8]) -> bool {
        match &self.ext_key_usage {
            None => true,
            Some(list) => list.iter().any(|o| o == purpose || o == OID_ANY_EKU),
        }
    }
}
