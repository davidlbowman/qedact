mod configuration;
mod metrics;
mod proxy;
#[cfg(test)]
mod tests;

use std::time::Duration;

use http::{Limits, Request, Responder, ServerConfig};
use service::{Service, TelemetrySink};
use telemetry::log::fail;

pub use configuration::{Settings, DEFAULT_UPSTREAM};

const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_HEAD: usize = 64 * 1024;

pub struct OpenRouterAdapter {
    settings: Settings,
    tls: Option<ServerConfig>,
}

impl OpenRouterAdapter {
    pub fn open(settings: Settings, tls: Option<ServerConfig>) -> OpenRouterAdapter {
        OpenRouterAdapter { settings, tls }
    }

    pub fn listen_address(&self) -> &str {
        &self.settings.listen
    }

    pub fn key_is_generated(&self) -> bool {
        self.settings.key_is_generated
    }

    pub fn serves_tls(&self) -> bool {
        self.tls.is_some()
    }

    pub fn serve(&self, service: &Service, sink: &dyn TelemetrySink) {
        let listen = &self.settings.listen;
        let limits = Limits { max_head: MAX_HEAD, max_body: self.settings.max_body };
        let handler = |request: &Request, responder: &mut Responder| proxy::handle(self, service, sink, request, responder);
        let served = http::serve_streaming(listen, self.settings.threads, limits, IDLE_CONNECTION_TIMEOUT, self.tls.as_ref(), handler);
        if let Err(error) = served {
            fail(&format!("listen on {listen}: {error}"));
        }
    }
}
