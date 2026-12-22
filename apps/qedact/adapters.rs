use clickhouse_adapter::ClickHouseAdapter;
use json_adapter::JsonAdapter;
use otlp_adapter::OtlpAdapter;
use prompt_adapter::PromptAdapter;
use prompt_format::Format;
use service::{Adapter, TelemetrySink};
use telemetry::metrics::Metrics;

fn prompt_formats() -> Vec<Format> {
    vec![openrouter_format::format()]
}

pub fn usage() -> String {
    [prompt_adapter::usage(&prompt_formats()), json_adapter::USAGE.to_string(), clickhouse_adapter::USAGE.to_string()].join("\n\n")
}

pub struct AdapterSettings {
    otlp: otlp_adapter::Settings,
    prompts: Option<prompt_adapter::Settings>,
    json: Option<json_adapter::Settings>,
    clickhouse: Option<clickhouse_adapter::Settings>,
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
            json: json_adapter::Settings::from_environment()?,
            clickhouse: clickhouse_adapter::Settings::from_environment()?,
        })
    }

    pub fn open(self, metrics: &Metrics) -> Adapters {
        let tls = self.otlp.listening.http_tls.clone();
        let mut others: Vec<Box<dyn Adapter>> = Vec::new();
        if let Some(prompts) = self.prompts {
            others.push(Box::new(PromptAdapter::open(prompts, tls.clone())));
        }
        if let Some(json) = self.json {
            others.push(Box::new(JsonAdapter::open(json, tls.clone())));
        }
        if let Some(clickhouse) = self.clickhouse {
            others.push(Box::new(ClickHouseAdapter::open(clickhouse, tls)));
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
