mod client;
mod codec;
mod der;
mod error;
mod handshake;
mod keys;
pub mod pem;
mod record;
mod server;
mod suite;
mod verify;
mod x509;

pub use client::ClientConfig;
pub use error::{Alert, Error};
pub use handshake::{SECP256R1, X25519};
pub use keys::{CertifiedKey, SigningKey};
pub use record::{TlsReader, TlsStream, TlsWriter};
pub use server::ServerConfig;
pub use suite::{TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384, TLS_CHACHA20_POLY1305_SHA256};
pub use verify::{RootStore, DEFAULT_CA_FILE};
pub use x509::Certificate;

#[cfg(test)]
mod fuzz;
#[cfg(test)]
mod scripted_server;
#[cfg(test)]
mod tests;
