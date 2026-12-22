mod caller;
mod configuration;
mod metrics;
mod proxy;

use http::{Limits, Request, Responder, ServerConfig};
use service::listener::Listener;
use service::{Adapter, Service, TelemetrySink};
use telemetry::log::{self, Field};

pub use configuration::{usage, Settings};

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
        let limits = Limits { max_head: MAX_HEAD, max_body: self.settings.max_body };
        let listener = Listener { address: &self.settings.listen, threads: self.settings.threads, limits, tls: self.tls.as_ref() };
        listener.serve_streaming(|request: &Request, responder: &mut Responder| proxy::answer(self, service, sink, request, responder));
    }
}
