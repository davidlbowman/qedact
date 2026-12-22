mod columns;
mod configuration;
mod insert;
mod metrics;
mod parameters;
mod proxy;
mod redaction;
mod rows;
mod statement;
#[cfg(test)]
mod tests;

use http::{Limits, Request, ServerConfig};
use service::listener::Listener;
use service::{Adapter, Service, TelemetrySink};
use telemetry::log::Field;

pub use configuration::{Settings, TypedColumns, USAGE};
pub use statement::quoted_name;

const MAX_HEAD: usize = 256 * 1024;

pub struct ClickHouseAdapter {
    settings: Settings,
    tls: Option<ServerConfig>,
}

impl ClickHouseAdapter {
    pub fn open(settings: Settings, tls: Option<ServerConfig>) -> ClickHouseAdapter {
        ClickHouseAdapter { settings, tls }
    }
}

impl Adapter for ClickHouseAdapter {
    fn status(&self) -> Vec<(&'static str, Field<'_>)> {
        vec![("clickhouse", Field::Text(&self.settings.listen))]
    }

    fn serve(&self, service: &Service, sink: &dyn TelemetrySink) {
        let limits = Limits { max_head: MAX_HEAD, max_body: self.settings.max_body };
        let listener = Listener { address: &self.settings.listen, threads: self.settings.threads, limits, tls: self.tls.as_ref() };
        listener.serve(|request: &Request| proxy::answer(&self.settings, service, sink, request));
    }
}
