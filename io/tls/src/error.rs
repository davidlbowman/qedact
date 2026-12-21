use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Protocol(Alert, String),
    PeerAlert(Alert),
    BadCertificate(String),
    UnknownIssuer(String),
    Expired(String),
    WrongName(String),
    Config(String),
    Io(std::io::ErrorKind, String),
    Closed,
}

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

const KNOWN_ALERTS: [Alert; 27] = [
    Alert::CloseNotify,
    Alert::UnexpectedMessage,
    Alert::BadRecordMac,
    Alert::RecordOverflow,
    Alert::HandshakeFailure,
    Alert::BadCertificate,
    Alert::UnsupportedCertificate,
    Alert::CertificateRevoked,
    Alert::CertificateExpired,
    Alert::CertificateUnknown,
    Alert::IllegalParameter,
    Alert::UnknownCa,
    Alert::AccessDenied,
    Alert::DecodeError,
    Alert::DecryptError,
    Alert::ProtocolVersion,
    Alert::InsufficientSecurity,
    Alert::InternalError,
    Alert::InappropriateFallback,
    Alert::UserCanceled,
    Alert::MissingExtension,
    Alert::UnsupportedExtension,
    Alert::UnrecognizedName,
    Alert::BadCertificateStatusResponse,
    Alert::UnknownPskIdentity,
    Alert::CertificateRequired,
    Alert::NoApplicationProtocol,
];

impl Alert {
    pub fn from_byte(byte: u8) -> Alert {
        KNOWN_ALERTS.iter().copied().find(|alert| alert.byte() == byte).unwrap_or(Alert::Other)
    }

    pub fn byte(self) -> u8 {
        self as u8
    }

    pub fn is_warning(self) -> bool {
        self == Alert::CloseNotify || self == Alert::UserCanceled
    }
}

impl Error {
    pub fn protocol(alert: Alert, reason: &str) -> Error {
        Error::Protocol(alert, reason.to_string())
    }

    pub fn bad_certificate(reason: &str) -> Error {
        Error::BadCertificate(reason.to_string())
    }

    pub fn config(reason: &str) -> Error {
        Error::Config(reason.to_string())
    }

    pub fn alert_to_send(&self) -> Option<Alert> {
        match self {
            Error::Protocol(alert, _) => Some(*alert),
            Error::PeerAlert(_) | Error::Closed | Error::Io(..) => None,
            Error::BadCertificate(_) | Error::WrongName(_) => Some(Alert::BadCertificate),
            Error::UnknownIssuer(_) => Some(Alert::UnknownCa),
            Error::Expired(_) => Some(Alert::CertificateExpired),
            Error::Config(_) => Some(Alert::InternalError),
        }
    }
}

pub fn decode_error(reason: &str) -> Error {
    Error::protocol(Alert::DecodeError, reason)
}

pub fn illegal_parameter(reason: &str) -> Error {
    Error::protocol(Alert::IllegalParameter, reason)
}

pub fn unexpected_message(reason: &str) -> Error {
    Error::protocol(Alert::UnexpectedMessage, reason)
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Protocol(alert, reason) => write!(formatter, "TLS protocol error ({alert:?}): {reason}"),
            Error::PeerAlert(alert) => write!(formatter, "TLS peer sent alert {alert:?}"),
            Error::BadCertificate(reason) => write!(formatter, "bad certificate: {reason}"),
            Error::UnknownIssuer(reason) => write!(formatter, "untrusted certificate: {reason}"),
            Error::Expired(reason) => write!(formatter, "certificate expired or not yet valid: {reason}"),
            Error::WrongName(reason) => write!(formatter, "certificate name mismatch: {reason}"),
            Error::Config(reason) => write!(formatter, "TLS configuration: {reason}"),
            Error::Io(_, reason) => write!(formatter, "TLS I/O: {reason}"),
            Error::Closed => write!(formatter, "TLS connection closed"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Error {
        Error::Io(error.kind(), error.to_string())
    }
}

impl From<Error> for std::io::Error {
    fn from(error: Error) -> std::io::Error {
        let kind = match &error {
            Error::Io(kind, _) => *kind,
            Error::Closed => std::io::ErrorKind::BrokenPipe,
            Error::PeerAlert(Alert::CloseNotify) => std::io::ErrorKind::UnexpectedEof,
            _ => std::io::ErrorKind::InvalidData,
        };
        std::io::Error::new(kind, error.to_string())
    }
}
