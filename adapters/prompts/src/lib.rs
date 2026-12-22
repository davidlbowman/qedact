mod caller;
mod configuration;
mod metrics;
mod proxy;

use std::time::Duration;

use http::{Limits, Request, Responder, ServerConfig};
use service::{Adapter, Service, TelemetrySink};
use telemetry::log::{self, fail, Field};

pub use configuration::{usage, Settings};

const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_HEAD: usize = 64 * 1024;

pub struct PromptAdapter {
    settings: Settings,
    tls: Option<ServerConfig>,
}

impl PromptAdapter {
    pub fn open(settings: Settings, tls: Option<ServerConfig>) -> PromptAdapter {
        if settings.key_is_generated {
            log::warn("QEDACT_PROMPT_KEY is unset: stand-ins come from a key made at this start, so they change when qedact restarts", &[]);
        }
        PromptAdapter { settings, tls }
    }
}

impl Adapter for PromptAdapter {
    fn status(&self) -> Vec<(&'static str, Field<'_>)> {
        vec![("prompts", Field::Text(&self.settings.listen)), ("prompt_format", Field::Text(self.settings.format.name))]
    }

    fn serve(&self, service: &Service, sink: &dyn TelemetrySink) {
        let listen = &self.settings.listen;
        let limits = Limits { max_head: MAX_HEAD, max_body: self.settings.max_body };
        let handler = |request: &Request, responder: &mut Responder| proxy::handle(self, service, sink, request, responder);
        let served = http::serve_streaming(listen, self.settings.threads, limits, IDLE_CONNECTION_TIMEOUT, self.tls.as_ref(), handler);
        if let Err(error) = served {
            fail(&format!("listen on {listen}: {error}"));
        }
    }
}
