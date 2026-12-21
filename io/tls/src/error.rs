//! What can go wrong, and the alert that says so to the peer.

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The peer broke the protocol; the alert is the one we send.
    Protocol(Alert, String),
    /// The peer sent us an alert.
    PeerAlert(Alert),
    /// A certificate is malformed or fails a check.
    BadCertificate(String),
    /// The chain doesn't lead to a trust anchor.
    UnknownIssuer(String),
    /// A certificate is outside its validity period.
    Expired(String),
    /// The certificate is not for the name we asked for.
    WrongName(String),
    /// A key or configuration we can't use.
    Config(String),
    Io(std::io::ErrorKind, String),
    /// The connection was closed, by close_notify or after an error.
    Closed,
}

/// TLS alert descriptions (RFC 8446, section 6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alert {
    CloseNotify = 0,
    UnexpectedMessage = 10,
    BadRecordMac = 20,
    RecordOverflow = 22,
    HandshakeFailure = 40,
    BadCertificate = 42,
    UnsupportedCertificate = 43,
    CertificateRevoked = 44,
    CertificateExpired = 45,
    CertificateUnknown = 46,
    IllegalParameter = 47,
    UnknownCa = 48,
    AccessDenied = 49,
    DecodeError = 50,
    DecryptError = 51,
    ProtocolVersion = 70,
    InsufficientSecurity = 71,
    InternalError = 80,
    InappropriateFallback = 86,
    UserCanceled = 90,
    MissingExtension = 109,
    UnsupportedExtension = 110,
    UnrecognizedName = 112,
    BadCertificateStatusResponse = 113,
    UnknownPskIdentity = 115,
    CertificateRequired = 116,
    NoApplicationProtocol = 120,
    Other = 255,
}

impl Alert {
    pub fn from_byte(b: u8) -> Alert {
        match b {
            0 => Alert::CloseNotify,
            10 => Alert::UnexpectedMessage,
            20 => Alert::BadRecordMac,
            22 => Alert::RecordOverflow,
            40 => Alert::HandshakeFailure,
            42 => Alert::BadCertificate,
            43 => Alert::UnsupportedCertificate,
            44 => Alert::CertificateRevoked,
            45 => Alert::CertificateExpired,
            46 => Alert::CertificateUnknown,
            47 => Alert::IllegalParameter,
            48 => Alert::UnknownCa,
            49 => Alert::AccessDenied,
            50 => Alert::DecodeError,
            51 => Alert::DecryptError,
            70 => Alert::ProtocolVersion,
            71 => Alert::InsufficientSecurity,
            80 => Alert::InternalError,
            86 => Alert::InappropriateFallback,
            90 => Alert::UserCanceled,
            109 => Alert::MissingExtension,
            110 => Alert::UnsupportedExtension,
            112 => Alert::UnrecognizedName,
            113 => Alert::BadCertificateStatusResponse,
            115 => Alert::UnknownPskIdentity,
            116 => Alert::CertificateRequired,
            120 => Alert::NoApplicationProtocol,
            _ => Alert::Other,
        }
    }

    pub fn byte(self) -> u8 {
        self as u8
    }
}

impl Error {
    /// The alert to send for this error, if any.
    pub fn alert(&self) -> Option<Alert> {
        match self {
            Error::Protocol(a, _) => Some(*a),
            Error::PeerAlert(_) | Error::Closed | Error::Io(..) => None,
            Error::BadCertificate(_) | Error::WrongName(_) => Some(Alert::BadCertificate),
            Error::UnknownIssuer(_) => Some(Alert::UnknownCa),
            Error::Expired(_) => Some(Alert::CertificateExpired),
            Error::Config(_) => Some(Alert::InternalError),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Protocol(a, why) => write!(f, "TLS protocol error ({a:?}): {why}"),
            Error::PeerAlert(a) => write!(f, "TLS peer sent alert {a:?}"),
            Error::BadCertificate(why) => write!(f, "bad certificate: {why}"),
            Error::UnknownIssuer(why) => write!(f, "untrusted certificate: {why}"),
            Error::Expired(why) => write!(f, "certificate expired or not yet valid: {why}"),
            Error::WrongName(why) => write!(f, "certificate name mismatch: {why}"),
            Error::Config(why) => write!(f, "TLS configuration: {why}"),
            Error::Io(_, why) => write!(f, "TLS I/O: {why}"),
            Error::Closed => write!(f, "TLS connection closed"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e.kind(), e.to_string())
    }
}

impl From<Error> for std::io::Error {
    fn from(e: Error) -> std::io::Error {
        let kind = match &e {
            Error::Io(kind, _) => *kind,
            Error::Closed => std::io::ErrorKind::BrokenPipe,
            Error::PeerAlert(Alert::CloseNotify) => std::io::ErrorKind::UnexpectedEof,
            _ => std::io::ErrorKind::InvalidData,
        };
        std::io::Error::new(kind, e.to_string())
    }
}

pub fn decode_error(why: &str) -> Error {
    Error::Protocol(Alert::DecodeError, why.to_string())
}

pub fn illegal(why: &str) -> Error {
    Error::Protocol(Alert::IllegalParameter, why.to_string())
}

pub fn unexpected(why: &str) -> Error {
    Error::Protocol(Alert::UnexpectedMessage, why.to_string())
}
