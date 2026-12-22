mod authorization;
mod configuration;
mod metrics;
mod options;
mod scan;
#[cfg(test)]
mod tests;

use std::time::Duration;

use http::{Limits, Request, ServerConfig};
use service::{Adapter, Service, TelemetrySink};
use telemetry::log::{fail, Field};

pub use configuration::{Settings, USAGE};

const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_HEAD: usize = 16 * 1024;

pub struct JsonAdapter {
    settings: Settings,
    tls: Option<ServerConfig>,
}

impl JsonAdapter {
    pub fn open(settings: Settings, tls: Option<ServerConfig>) -> JsonAdapter {
        JsonAdapter { settings, tls }
    }
}

impl Adapter for JsonAdapter {
    fn status(&self) -> Vec<(&'static str, Field<'_>)> {
        vec![("json", Field::Text(&self.settings.listen)), ("json_token", Field::Flag(self.settings.token.is_some()))]
    }

    fn serve(&self, service: &Service, sink: &dyn TelemetrySink) {
        let listen = &self.settings.listen;
        let limits = Limits { max_head: MAX_HEAD, max_body: self.settings.max_body };
        let handler = |request: &Request| scan::answer(&self.settings, service, sink, request);
        if let Err(error) = http::serve_with(listen, self.settings.threads, limits, IDLE_CONNECTION_TIMEOUT, self.tls.as_ref(), handler) {
            fail(&format!("listen on {listen}: {error}"));
        }
    }
}
