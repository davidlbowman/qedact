use crate::der::{self, DerReader};
use crate::error::Error;
use crate::keys::PublicKey;

const OID_BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
const OID_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];
const OID_EXTENDED_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x25];
const OID_SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11];
const OID_NAME_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x1e];
const OID_CERTIFICATE_POLICIES: &[u8] = &[0x55, 0x1d, 0x20];
const OID_ANY_EXTENDED_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x25, 0x00];
const OID_COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
pub const OID_SERVER_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
pub const OID_CLIENT_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x02];

pub const KEY_USAGE_DIGITAL_SIGNATURE: u16 = 1 << 0;
pub const KEY_USAGE_KEY_CERT_SIGN: u16 = 1 << 5;

const VERSION_3: u64 = 2;
const DNS_NAME: u8 = der::context_specific_primitive(2);
const IP_ADDRESS: u8 = der::context_specific_primitive(7);
const SECONDS_PER_DAY: i64 = 86400;

#[derive(Clone, Debug)]
pub struct Certificate {
    pub encoding: Vec<u8>,
    pub to_be_signed: Vec<u8>,
    pub signature_algorithm: Vec<u8>,
    pub signature: Vec<u8>,
    pub issuer: Vec<u8>,
    pub subject: Vec<u8>,
    pub not_before: i64,
    pub not_after: i64,
    pub public_key: PublicKey,
    pub is_certificate_authority: bool,
    pub path_length_limit: Option<u64>,
    pub key_usage: Option<u16>,
    pub extended_key_usage: Option<Vec<Vec<u8>>>,
    pub dns_names: Vec<String>,
    pub ip_addresses: Vec<Vec<u8>>,
    pub has_name_constraints: bool,
}

fn days_since_unix_epoch(year: i64, month: i64, day: i64) -> i64 {
    let year_from_march = if month <= 2 { year - 1 } else { year };
    let era = if year_from_march >= 0 { year_from_march } else { year_from_march - 399 } / 400;
    let year_of_era = year_from_march - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

fn decimal(digits: &[u8]) -> Result<i64, Error> {
    let mut value = 0i64;
    for &digit in digits {
        if !digit.is_ascii_digit() {
            return Err(Error::bad_certificate("bad time"));
        }
        value = value * 10 + (digit - b'0') as i64;
    }
    Ok(value)
}

pub fn parse_time(tag: u8, text: &[u8]) -> Result<i64, Error> {
    let (year, month_onward) = if tag == der::UTC_TIME {
        if text.len() != 13 {
            return Err(Error::bad_certificate("bad UTCTime"));
        }
        let two_digit_year = decimal(&text[..2])?;
        (if two_digit_year < 50 { 2000 + two_digit_year } else { 1900 + two_digit_year }, &text[2..])
    } else if tag == der::GENERALIZED_TIME {
        if text.len() != 15 {
            return Err(Error::bad_certificate("bad GeneralizedTime"));
        }
        (decimal(&text[..4])?, &text[4..])
    } else {
        return Err(Error::bad_certificate("bad time type"));
    };
    if month_onward[10] != b'Z' {
        return Err(Error::bad_certificate("time not in UTC"));
    }
    let month = decimal(&month_onward[0..2])?;
    let day = decimal(&month_onward[2..4])?;
    let hour = decimal(&month_onward[4..6])?;
    let minute = decimal(&month_onward[6..8])?;
    let second = decimal(&month_onward[8..10])?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return Err(Error::bad_certificate("bad time fields"));
    }
    Ok(days_since_unix_epoch(year, month, day) * SECONDS_PER_DAY + hour * 3600 + minute * 60 + second)
}

fn element_with_tag<'a>(reader: &mut DerReader<'a>, tag: u8, missing: &str) -> Result<der::Element<'a>, Error> {
    reader.element_with_tag(tag).map_err(|_| Error::bad_certificate(missing))
}

impl Certificate {
    pub fn parse(encoding: &[u8]) -> Result<Certificate, Error> {
        let mut outer = DerReader::new(der::only_element(encoding, der::SEQUENCE)?);
        let to_be_signed = element_with_tag(&mut outer, der::SEQUENCE, "no TBSCertificate")?;
        let signature_algorithm = outer.expect(der::SEQUENCE)?;
        let signature = der::octet_aligned_bit_string(outer.expect(der::BIT_STRING)?)?;
        outer.finish()?;

        let mut fields = DerReader::new(to_be_signed.contents);
        let version = match fields.optional(der::context_specific_constructed(0))? {
            Some(version) => der::small_unsigned(der::only_element(version, der::INTEGER)?)?,
            None => 0,
        };
        if version > VERSION_3 {
            return Err(Error::bad_certificate("unknown certificate version"));
        }
        let _serial_number = fields.expect(der::INTEGER)?;
        if fields.expect(der::SEQUENCE)? != signature_algorithm {
            return Err(Error::bad_certificate("signature algorithms differ"));
        }
        let issuer = element_with_tag(&mut fields, der::SEQUENCE, "bad issuer")?;
        let mut validity = fields.sequence()?;
        let not_before = validity.element()?;
        let not_after = validity.element()?;
        validity.finish()?;
        let subject = element_with_tag(&mut fields, der::SEQUENCE, "bad subject")?;
        let subject_public_key_info = element_with_tag(&mut fields, der::SEQUENCE, "bad public key")?;
        let public_key = PublicKey::from_subject_public_key_info(subject_public_key_info.contents)?;
        let _issuer_unique_id = fields.optional(der::context_specific_primitive(1))?;
        let _subject_unique_id = fields.optional(der::context_specific_primitive(2))?;
        let mut certificate = Certificate {
            encoding: encoding.to_vec(),
            to_be_signed: to_be_signed.encoding.to_vec(),
            signature_algorithm: signature_algorithm.to_vec(),
            signature: signature.to_vec(),
            issuer: issuer.encoding.to_vec(),
            subject: subject.encoding.to_vec(),
            not_before: parse_time(not_before.tag, not_before.contents)?,
            not_after: parse_time(not_after.tag, not_after.contents)?,
            public_key,
            is_certificate_authority: false,
            path_length_limit: None,
            key_usage: None,
            extended_key_usage: None,
            dns_names: Vec::new(),
            ip_addresses: Vec::new(),
            has_name_constraints: false,
        };
        if let Some(extensions) = fields.optional(der::context_specific_constructed(3))? {
            if version != VERSION_3 {
                return Err(Error::bad_certificate("extensions before version 3"));
            }
            certificate.read_extensions(extensions)?;
        }
        fields.finish()?;
        Ok(certificate)
    }

    fn read_extensions(&mut self, contents: &[u8]) -> Result<(), Error> {
        let mut extensions = DerReader::new(der::only_element(contents, der::SEQUENCE)?);
        let mut seen_oids: Vec<&[u8]> = Vec::new();
        while !extensions.is_empty() {
            let mut extension = extensions.sequence()?;
            let oid = extension.expect(der::OBJECT_IDENTIFIER)?;
            if seen_oids.contains(&oid) {
                return Err(Error::bad_certificate("repeated extension"));
            }
            seen_oids.push(oid);
            let is_critical = extension.optional(der::BOOLEAN)? == Some(der::DER_TRUE);
            let value = extension.expect(der::OCTET_STRING)?;
            extension.finish()?;
            self.read_extension(oid, is_critical, value)?;
        }
        Ok(())
    }

    fn read_extension(&mut self, oid: &[u8], is_critical: bool, value: &[u8]) -> Result<(), Error> {
        if oid == OID_BASIC_CONSTRAINTS {
            let mut constraints = DerReader::new(der::only_element(value, der::SEQUENCE)?);
            if let Some(is_certificate_authority) = constraints.optional(der::BOOLEAN)? {
                self.is_certificate_authority = is_certificate_authority == der::DER_TRUE;
            }
            if let Some(limit) = constraints.optional(der::INTEGER)? {
                self.path_length_limit = Some(der::small_unsigned(limit)?);
            }
            constraints.finish()?;
        } else if oid == OID_KEY_USAGE {
            self.key_usage = Some(key_usage_bits(der::only_element(value, der::BIT_STRING)?)?);
        } else if oid == OID_EXTENDED_KEY_USAGE {
            let mut purposes = DerReader::new(der::only_element(value, der::SEQUENCE)?);
            let mut oids = Vec::new();
            while !purposes.is_empty() {
                oids.push(purposes.expect(der::OBJECT_IDENTIFIER)?.to_vec());
            }
            self.extended_key_usage = Some(oids);
        } else if oid == OID_SUBJECT_ALT_NAME {
            self.read_subject_alt_names(value)?;
        } else if oid == OID_NAME_CONSTRAINTS {
            self.has_name_constraints = true;
        } else if oid != OID_CERTIFICATE_POLICIES && is_critical {
            return Err(Error::bad_certificate("unknown critical extension"));
        }
        Ok(())
    }

    fn read_subject_alt_names(&mut self, value: &[u8]) -> Result<(), Error> {
        let mut names = DerReader::new(der::only_element(value, der::SEQUENCE)?);
        while !names.is_empty() {
            let name = names.element()?;
            if name.tag == DNS_NAME {
                let dns_name = std::str::from_utf8(name.contents).ok().filter(|text| text.is_ascii()).ok_or_else(|| Error::bad_certificate("bad dNSName"))?;
                self.dns_names.push(dns_name.to_ascii_lowercase());
            } else if name.tag == IP_ADDRESS {
                if name.contents.len() != 4 && name.contents.len() != 16 {
                    return Err(Error::bad_certificate("bad iPAddress"));
                }
                self.ip_addresses.push(name.contents.to_vec());
            }
        }
        Ok(())
    }

    pub fn common_name(&self) -> String {
        let Ok(mut relative_names) = DerReader::new(&self.subject).sequence() else {
            return String::new();
        };
        while let Ok(attributes) = relative_names.expect(der::SET) {
            let mut attributes = DerReader::new(attributes);
            while let Ok(mut attribute) = attributes.sequence() {
                if attribute.expect(der::OBJECT_IDENTIFIER).ok() == Some(OID_COMMON_NAME) {
                    if let Ok(value) = attribute.element() {
                        return String::from_utf8_lossy(value.contents).to_string();
                    }
                }
            }
        }
        String::new()
    }

    pub fn allows_purpose(&self, purpose: &[u8]) -> bool {
        match &self.extended_key_usage {
            None => true,
            Some(purposes) => purposes.iter().any(|oid| oid == purpose || oid == OID_ANY_EXTENDED_KEY_USAGE),
        }
    }
}

fn key_usage_bits(bit_string: &[u8]) -> Result<u16, Error> {
    let Some((&unused_bits, bytes)) = bit_string.split_first() else {
        return Err(Error::bad_certificate("bad keyUsage"));
    };
    if unused_bits > 7 {
        return Err(Error::bad_certificate("bad keyUsage"));
    }
    let mut bits: u16 = 0;
    for (byte_index, &byte) in bytes.iter().take(2).enumerate() {
        for bit in 0..8 {
            if byte & (0x80 >> bit) != 0 {
                bits |= 1 << (byte_index * 8 + bit);
            }
        }
    }
    Ok(bits)
}
