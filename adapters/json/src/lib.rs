mod authorization;
mod configuration;
mod metrics;
mod options;
mod scan;
#[cfg(test)]
mod tests;

use http::{Limits, Request, ServerConfig};
use service::listener::Listener;
use service::{Adapter, Service, TelemetrySink};
use telemetry::log::Field;

pub use configuration::{Settings, USAGE};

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
        let limits = Limits { max_head: MAX_HEAD, max_body: self.settings.max_body };
        let listener = Listener { address: &self.settings.listen, threads: self.settings.threads, limits, tls: self.tls.as_ref() };
        listener.serve(|request: &Request| scan::answer(&self.settings, service, sink, request));
    }
}
