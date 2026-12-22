use crate::error::Error;
use crate::pem;
use crate::x509::{Certificate, KEY_USAGE_DIGITAL_SIGNATURE, KEY_USAGE_KEY_CERT_SIGN};
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};

const MAX_PATH_LENGTH: usize = 10;
const MAX_SIGNATURE_CHECKS: usize = 100;

#[derive(Clone, Default)]
pub struct RootStore {
    roots: Vec<Certificate>,
    roots_by_subject: HashMap<Vec<u8>, Vec<usize>>,
}

impl RootStore {
    pub fn new() -> RootStore {
        RootStore::default()
    }

    pub fn add(&mut self, root: Certificate) {
        self.roots_by_subject.entry(root.subject.clone()).or_default().push(self.roots.len());
        self.roots.push(root);
    }

    pub fn add_pem(&mut self, text: &str) -> Result<usize, Error> {
        let mut added = 0;
        for encoding in pem::certificates(text)? {
            if let Ok(root) = Certificate::parse(&encoding) {
                self.add(root);
                added += 1;
            }
        }
        Ok(added)
    }

    pub fn from_pem_file(path: &str) -> Result<RootStore, Error> {
        let mut store = RootStore::new();
        if store.add_pem(&pem::read_file(path)?)? == 0 {
            return Err(Error::Config(format!("{path}: no usable CA certificates")));
        }
        Ok(store)
    }

    pub fn len(&self) -> usize {
        self.roots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    fn roots_named_as_issuer_of(&self, certificate: &Certificate) -> impl Iterator<Item = &Certificate> {
        self.roots_by_subject.get(&certificate.issuer).into_iter().flatten().map(|&index| &self.roots[index])
    }
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

fn check_validity_period(certificate: &Certificate, time: i64) -> Result<(), Error> {
    if time < certificate.not_before || time > certificate.not_after {
        return Err(Error::Expired(format!(
            "'{}' is valid from {} to {} (Unix time), not at {}",
            certificate.common_name(),
            certificate.not_before,
            certificate.not_after,
            time
        )));
    }
    Ok(())
}

fn check_may_issue(issuer: &Certificate, certificate_authorities_below: usize) -> Result<(), Error> {
    let refuse = |reason: &str| Err(Error::BadCertificate(format!("'{}' {reason}", issuer.common_name())));
    if !issuer.is_certificate_authority {
        return refuse("is not a CA");
    }
    if issuer.key_usage.is_some_and(|usage| usage & KEY_USAGE_KEY_CERT_SIGN == 0) {
        return refuse("may not sign certificates");
    }
    if issuer.path_length_limit.is_some_and(|limit| certificate_authorities_below as u64 > limit) {
        return refuse("exceeds its path length");
    }
    if issuer.has_name_constraints {
        return refuse("has name constraints, which aren't supported");
    }
    Ok(())
}


pub fn verify_chain<'a>(chain: &'a [Certificate], roots: &'a RootStore, time: i64, purpose: &[u8]) -> Result<Vec<&'a Certificate>, Error> {
    let Some(leaf) = chain.first() else {
        return Err(Error::bad_certificate("no certificate"));
    };
    if !leaf.allows_purpose(purpose) {
        return Err(Error::bad_certificate("the certificate isn't for this purpose (extKeyUsage)"));
    }
    if leaf.key_usage.is_some_and(|usage| usage & KEY_USAGE_DIGITAL_SIGNATURE == 0) {
        return Err(Error::bad_certificate("the certificate's key may not sign (keyUsage)"));
    }
    if leaf.has_name_constraints {
        return Err(Error::bad_certificate("name constraints aren't supported"));
    }
    check_validity_period(leaf, time)?;
    let mut search = PathSearch {
        chain,
        roots,
        time,
        purpose,
        path: vec![leaf],
        signature_checks_left: MAX_SIGNATURE_CHECKS,
        last_error: Error::UnknownIssuer(format!("no trusted issuer for '{}'", leaf.common_name())),
    };
    if search.extend_to_root() {
        Ok(search.path)
    } else {
        Err(search.last_error)
    }
}

struct PathSearch<'a, 'p> {
    chain: &'a [Certificate],
    roots: &'a RootStore,
    time: i64,
    purpose: &'p [u8],
    path: Vec<&'a Certificate>,
    signature_checks_left: usize,
    last_error: Error,
}

impl<'a, 'p> PathSearch<'a, 'p> {
    fn check_issued(&mut self, certificate: &Certificate, issuer: &Certificate, certificate_authorities_below: usize) -> Result<(), Error> {
        check_may_issue(issuer, certificate_authorities_below)?;
        check_validity_period(issuer, self.time)?;
        if self.is_out_of_signature_checks() {
            return Err(Error::UnknownIssuer("too many candidate issuers to check".to_string()));
        }
        self.signature_checks_left -= 1;
        issuer.public_key.verify_certificate_signature(&certificate.signature_algorithm, &certificate.to_be_signed, &certificate.signature)
    }

    fn is_out_of_signature_checks(&self) -> bool {
        self.signature_checks_left == 0
    }

    fn extend_to_root(&mut self) -> bool {
        let current = *self.path.last().expect("the path starts with the leaf");
        let certificate_authorities_below = self.path.len() - 1;
        let roots = self.roots;
        for root in roots.roots_named_as_issuer_of(current) {
            match self.check_issued(current, root, certificate_authorities_below) {
                Ok(()) => {
                    self.path.push(root);
                    return true;
                }
                Err(error) => self.last_error = error,
            }
        }
        if self.path.len() + 1 >= MAX_PATH_LENGTH {
            self.last_error = Error::UnknownIssuer("the chain is too long".to_string());
            return false;
        }
        let chain = self.chain;
        for intermediate in &chain[1..] {
            if self.is_out_of_signature_checks() {
                return false;
            }
            if intermediate.subject != current.issuer || self.path.iter().any(|on_path| on_path.encoding == intermediate.encoding) {
                continue;
            }
            let checked = self.check_issued(current, intermediate, certificate_authorities_below).and_then(|_| {
                if intermediate.allows_purpose(self.purpose) {
                    Ok(())
                } else {
                    Err(Error::bad_certificate("an intermediate doesn't allow this purpose"))
                }
            });
            match checked {
                Ok(()) => {
                    self.path.push(intermediate);
                    if self.extend_to_root() {
                        return true;
                    }
                    self.path.pop();
                }
                Err(error) => self.last_error = error,
            }
        }
        false
    }
}

pub fn parse_ip_address(host: &str) -> Option<Vec<u8>> {
    if let Ok(address) = host.parse::<Ipv4Addr>() {
        return Some(address.octets().to_vec());
    }
    host.parse::<Ipv6Addr>().ok().map(|address| address.octets().to_vec())
}

pub fn dns_name_matches(pattern: &str, host: &str) -> bool {
    let pattern = pattern.strip_suffix('.').unwrap_or(pattern);
    let host = host.strip_suffix('.').unwrap_or(host);
    if pattern.is_empty() || host.is_empty() {
        return false;
    }
    if let Some(parent) = pattern.strip_prefix("*.") {
        let wildcard_covers_a_registrable_domain = parent.split('.').count() >= 2 && !parent.contains('*');
        let Some((leftmost_label, host_parent)) = host.split_once('.') else {
            return false;
        };
        return wildcard_covers_a_registrable_domain && !leftmost_label.is_empty() && host_parent.eq_ignore_ascii_case(parent);
    }
    !pattern.contains('*') && pattern.eq_ignore_ascii_case(host)
}

pub fn verify_name(leaf: &Certificate, host: &str) -> Result<(), Error> {
    if let Some(address) = parse_ip_address(host.trim_start_matches('[').trim_end_matches(']')) {
        if leaf.ip_addresses.contains(&address) {
            return Ok(());
        }
        return Err(Error::WrongName(format!("the certificate has no IP address {host}")));
    }
    let host_lowercase = host.to_ascii_lowercase();
    if leaf.dns_names.iter().any(|pattern| dns_name_matches(pattern, &host_lowercase)) {
        return Ok(());
    }
    Err(Error::WrongName(format!("the certificate is for {:?}, not {host}", leaf.dns_names)))
}
