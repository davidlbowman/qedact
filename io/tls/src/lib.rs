//! TLS 1.3 (RFC 8446), as a client and a server, in Rattle's Rust dialect.
//!
//! - Cipher suites: TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384 and
//!   TLS_CHACHA20_POLY1305_SHA256. Groups: x25519 and secp256r1.
//! - SNI, ALPN, HelloRetryRequest, KeyUpdate, close_notify and alerts. No TLS 1.2, no PSK
//!   resumption and no 0-RTT.
//! - The client checks the server's chain against trust anchors (`RootStore`), and its name;
//!   it can present a certificate if asked (mTLS). The server presents an ECDSA P-256 or
//!   Ed25519 certificate, and doesn't ask for one.
//!
//! Records, handshake messages, vectors and DER are read by the proved readers of `frame`.

pub mod client;
mod codec;
pub mod der;
pub mod error;
pub mod keys;
pub mod pem;
mod record;
pub mod server;
pub mod suite;
pub mod verify;
pub mod x509;

pub use client::{CertifiedKey, ClientConfig};
pub use error::{Alert, Error};
pub use keys::SigningKey;
pub use record::{TlsReader, TlsStream, TlsWriter};
pub use server::ServerConfig;
pub use verify::RootStore;
pub use x509::Certificate;

#[cfg(test)]
mod tests;
