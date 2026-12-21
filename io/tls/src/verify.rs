//! Chain building to trust anchors, and checking the leaf against a name (RFC 5280, RFC 6125).
//!
//! Checked on every certificate of a path, the anchor included: its validity period, a
//! supported signature by the next one up, and no name constraints (which aren't implemented,
//! so a path through a constrained CA is refused). Issuers must be CAs by basicConstraints,
//! with keyCertSign if they have keyUsage, and within their path length. The leaf must allow
//! the purpose (serverAuth or clientAuth) if it has extKeyUsage, and digitalSignature if it has
//! keyUsage. Revocation isn't checked.

use crate::error::Error;
use crate::x509::{Certificate, KU_DIGITAL_SIGNATURE, KU_KEY_CERT_SIGN};
use std::collections::HashMap;

/// The longest path, counting the leaf and the anchor.
const MAX_DEPTH: usize = 10;

/// Trusted CA certificates, by subject.
#[derive(Clone, Default)]
pub struct RootStore {
    roots: Vec<Certificate>,
    by_subject: HashMap<Vec<u8>, Vec<usize>>,
}

impl RootStore {
    pub fn new() -> RootStore {
        RootStore::default()
    }

    pub fn add(&mut self, cert: Certificate) {
        self.by_subject.entry(cert.subject.clone()).or_default().push(self.roots.len());
        self.roots.push(cert);
    }

    /// Every certificate in a PEM bundle that parses; returns how many were added. Ones that
    /// don't parse, such as those with unsupported keys, are skipped.
    pub fn add_pem(&mut self, text: &str) -> Result<usize, Error> {
        let mut added = 0;
        for der in crate::pem::certificates(text)? {
            if let Ok(cert) = Certificate::parse(&der) {
                self.add(cert);
                added += 1;
            }
        }
        Ok(added)
    }

    pub fn from_pem_file(path: &str) -> Result<RootStore, Error> {
        let mut store = RootStore::new();
        let n = store.add_pem(&crate::pem::read_file(path)?)?;
        if n == 0 {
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

    fn issuers_of(&self, cert: &Certificate) -> Vec<&Certificate> {
        match self.by_subject.get(&cert.issuer) {
            Some(list) => list.iter().map(|&i| &self.roots[i]).collect(),
            None => Vec::new(),
        }
    }
}

pub fn now() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => 0,
    }
}

fn check_time(cert: &Certificate, time: i64) -> Result<(), Error> {
    if time < cert.not_before || time > cert.not_after {
        return Err(Error::Expired(format!("'{}' is valid from {} to {} (Unix time), not at {}", cert.common_name(), cert.not_before, cert.not_after, time)));
    }
    Ok(())
}

/// May `issuer` sign `below` other CAs' certificates under it?
fn check_issuer(issuer: &Certificate, cas_below: usize) -> Result<(), Error> {
    if !issuer.ca {
        return Err(Error::BadCertificate(format!("'{}' is not a CA", issuer.common_name())));
    }
    if let Some(ku) = issuer.key_usage {
        if ku & KU_KEY_CERT_SIGN == 0 {
            return Err(Error::BadCertificate(format!("'{}' may not sign certificates", issuer.common_name())));
        }
    }
    if let Some(limit) = issuer.path_len {
        if cas_below as u64 > limit {
            return Err(Error::BadCertificate(format!("'{}' exceeds its path length", issuer.common_name())));
        }
    }
    if issuer.has_name_constraints {
        return Err(Error::BadCertificate(format!("'{}' has name constraints, which aren't supported", issuer.common_name())));
    }
    Ok(())
}

fn signed_by(cert: &Certificate, issuer: &Certificate) -> Result<(), Error> {
    issuer.public_key.verify_x509(&cert.signature_algorithm, &cert.tbs, &cert.signature)
}

/// Finds a path from `chain[0]` (the leaf) through certificates of `chain` to an anchor in
/// `roots`, valid at `time`, for `purpose` (an extKeyUsage OID). Returns the path, leaf first,
/// anchor last.
pub fn verify_chain<'a>(chain: &'a [Certificate], roots: &'a RootStore, time: i64, purpose: &[u8]) -> Result<Vec<&'a Certificate>, Error> {
    let Some(leaf) = chain.first() else {
        return Err(Error::BadCertificate("no certificate".to_string()));
    };
    if !leaf.allows_eku(purpose) {
        return Err(Error::BadCertificate("the certificate isn't for this purpose (extKeyUsage)".to_string()));
    }
    if let Some(ku) = leaf.key_usage {
        if ku & KU_DIGITAL_SIGNATURE == 0 {
            return Err(Error::BadCertificate("the certificate's key may not sign (keyUsage)".to_string()));
        }
    }
    if leaf.has_name_constraints {
        return Err(Error::BadCertificate("name constraints aren't supported".to_string()));
    }
    check_time(leaf, time)?;
    let mut path = vec![leaf];
    let mut last_error = Error::UnknownIssuer(format!("no trusted issuer for '{}'", leaf.common_name()));
    if extend(chain, roots, time, purpose, &mut path, &mut last_error) {
        return Ok(path);
    }
    Err(last_error)
}

fn extend<'a>(chain: &'a [Certificate], roots: &'a RootStore, time: i64, purpose: &[u8], path: &mut Vec<&'a Certificate>, error: &mut Error) -> bool {
    let current = *path.last().unwrap();
    let cas_below = path.len() - 1;
    // An anchor first.
    for root in roots.issuers_of(current) {
        let checked = check_issuer(root, cas_below).and_then(|_| check_time(root, time)).and_then(|_| signed_by(current, root));
        match checked {
            Ok(()) => {
                path.push(root);
                return true;
            }
            Err(e) => *error = e,
        }
    }
    if path.len() + 1 >= MAX_DEPTH {
        *error = Error::UnknownIssuer("the chain is too long".to_string());
        return false;
    }
    for candidate in &chain[1..] {
        if candidate.subject != current.issuer || path.iter().any(|p| p.der == candidate.der) {
            continue;
        }
        let checked = check_issuer(candidate, cas_below)
            .and_then(|_| check_time(candidate, time))
            .and_then(|_| signed_by(current, candidate))
            .and_then(|_| if candidate.allows_eku(purpose) { Ok(()) } else { Err(Error::BadCertificate("an intermediate doesn't allow this purpose".to_string())) });
        match checked {
            Ok(()) => {
                path.push(candidate);
                if extend(chain, roots, time, purpose, path, error) {
                    return true;
                }
                path.pop();
            }
            Err(e) => *error = e,
        }
    }
    false
}

/// An IPv4 or IPv6 address in text, as bytes.
pub fn parse_ip(host: &str) -> Option<Vec<u8>> {
    if let Ok(v4) = host.parse::<std::net::Ipv4Addr>() {
        return Some(v4.octets().to_vec());
    }
    if let Ok(v6) = host.parse::<std::net::Ipv6Addr>() {
        return Some(v6.octets().to_vec());
    }
    None
}

/// Whether a SAN dNSName pattern matches a host (both lowercase ASCII). A wildcard is only a
/// whole leftmost label `*`, matches exactly one label, and needs two labels after it.
pub fn dns_matches(pattern: &str, host: &str) -> bool {
    let pattern = pattern.strip_suffix('.').unwrap_or(pattern);
    let host = host.strip_suffix('.').unwrap_or(host);
    if pattern.is_empty() || host.is_empty() {
        return false;
    }
    if let Some(rest) = pattern.strip_prefix("*.") {
        if rest.split('.').count() < 2 || rest.contains('*') {
            return false;
        }
        let Some(dot) = host.find('.') else {
            return false;
        };
        let (label, tail) = (&host[..dot], &host[dot + 1..]);
        return !label.is_empty() && tail.eq_ignore_ascii_case(rest);
    }
    !pattern.contains('*') && pattern.eq_ignore_ascii_case(host)
}

/// Checks the leaf's subjectAltName against `host`, a DNS name or an IP address. There is no
/// fallback to the common name.
pub fn verify_name(leaf: &Certificate, host: &str) -> Result<(), Error> {
    let host_lower = host.to_ascii_lowercase();
    if let Some(ip) = parse_ip(host.trim_start_matches('[').trim_end_matches(']')) {
        if leaf.ip_addresses.iter().any(|a| *a == ip) {
            return Ok(());
        }
        return Err(Error::WrongName(format!("the certificate has no IP address {host}")));
    }
    if leaf.dns_names.iter().any(|p| dns_matches(p, &host_lower)) {
        return Ok(());
    }
    Err(Error::WrongName(format!("the certificate is for {:?}, not {host}", leaf.dns_names)))
}
