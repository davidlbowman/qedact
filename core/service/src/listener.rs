use std::io;
use std::time::Duration;

use http::{Limits, Request, Responder, Response, ServerConfig};
use telemetry::log::fail;

const HTTP_PROTOCOL: &[u8] = b"http/1.1";
const GRPC_PROTOCOL: &[u8] = b"h2";

pub const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);

pub struct Listener<'settings> {
    pub address: &'settings str,
    pub threads: usize,
    pub limits: Limits,
    pub tls: Option<&'settings ServerConfig>,
}

#[derive(Clone)]
pub struct ServerTls {
    pub http: ServerConfig,
    pub grpc: ServerConfig,
}

impl ServerTls {
    pub fn from_environment() -> Result<Option<ServerTls>, String> {
        let Some((certificate, key)) = settings::pair("QEDACT_TLS_CERT", "QEDACT_TLS_KEY")? else { return Ok(None) };
        let config = ServerConfig::from_pem_files(&certificate, &key).map_err(|error| format!("QEDACT_TLS_CERT and QEDACT_TLS_KEY: {error}"))?;
        Ok(Some(ServerTls { http: speaking(config.clone(), HTTP_PROTOCOL), grpc: speaking(config, GRPC_PROTOCOL) }))
    }
}

fn speaking(mut config: ServerConfig, protocol: &[u8]) -> ServerConfig {
    config.alpn = vec![protocol.to_vec()];
    config
}

impl Listener<'_> {
    pub fn serve(self, handler: impl Fn(&Request) -> Response + Sync) {
        let address = self.address;
        let served = http::serve_with(address, self.threads, self.limits, IDLE_CONNECTION_TIMEOUT, self.tls, handler);
        served.unwrap_or_else(|error| cannot_listen(address, &error));
    }

    pub fn serve_streaming(self, handler: impl Fn(&Request, &mut Responder) -> Option<Response> + Sync) {
        let address = self.address;
        let served = http::serve_streaming(address, self.threads, self.limits, IDLE_CONNECTION_TIMEOUT, self.tls, handler);
        served.unwrap_or_else(|error| cannot_listen(address, &error));
    }
}

pub fn cannot_listen(address: &str, error: &io::Error) -> ! {
    fail(&format!("listen on {address}: {error}"))
}
