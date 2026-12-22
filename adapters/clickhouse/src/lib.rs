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

use std::time::Duration;

use http::{Limits, Request, ServerConfig};
use service::{Adapter, Service, TelemetrySink};
use telemetry::log::{fail, Field};

pub use configuration::{Settings, TypedColumns, USAGE};
pub use statement::quoted_name;

const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);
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
        let listen = &self.settings.listen;
        let limits = Limits { max_head: MAX_HEAD, max_body: self.settings.max_body };
        let handler = |request: &Request| proxy::answer(&self.settings, service, sink, request);
        if let Err(error) = http::serve_with(listen, self.settings.threads, limits, IDLE_CONNECTION_TIMEOUT, self.tls.as_ref(), handler) {
            fail(&format!("listen on {listen}: {error}"));
        }
    }
}
