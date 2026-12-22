use otlp_adapter::OtlpAdapter;
use prompt_adapter::PromptAdapter;
use prompt_format::Format;
use service::{Adapter, TelemetrySink};
use telemetry::metrics::Metrics;

pub fn prompt_formats() -> Vec<Format> {
    vec![openrouter_format::format()]
}

pub struct AdapterSettings {
    otlp: otlp_adapter::Settings,
    prompts: Option<prompt_adapter::Settings>,
}

pub struct Adapters {
    otlp: OtlpAdapter,
    others: Vec<Box<dyn Adapter>>,
}

impl AdapterSettings {
    pub fn from_environment() -> Result<AdapterSettings, String> {
        Ok(AdapterSettings {
            otlp: otlp_adapter::Settings::from_environment()?,
            prompts: prompt_adapter::Settings::from_environment(prompt_formats())?,
        })
    }

    pub fn open(self, metrics: &Metrics) -> Adapters {
        let tls = self.otlp.listening.http_tls.clone();
        let mut others: Vec<Box<dyn Adapter>> = Vec::new();
        if let Some(prompts) = self.prompts {
            others.push(Box::new(PromptAdapter::open(prompts, tls)));
        }
        Adapters { otlp: OtlpAdapter::open(self.otlp, metrics), others }
    }
}

impl Adapters {
    pub fn all(&self) -> Vec<&dyn Adapter> {
        let mut all: Vec<&dyn Adapter> = vec![&self.otlp];
        all.extend(self.others.iter().map(|adapter| adapter.as_ref()));
        all
    }

    pub fn telemetry_sink(&self) -> &dyn TelemetrySink {
        &self.otlp
    }
}
