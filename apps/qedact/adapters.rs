use clickhouse_adapter::ClickHouseAdapter;
use json_adapter::JsonAdapter;
use otlp_adapter::OtlpAdapter;
use prompt_adapter::PromptAdapter;
use prompt_format::Format;
use service::listener::ServerTls;
use service::{Adapter, NoTelemetrySink, TelemetrySink};
use telemetry::metrics::Metrics;

const NOTHING_IS_ON: &str = "no input is on: set QEDACT_UPSTREAM for telemetry, or QEDACT_PROMPT_LISTEN, QEDACT_JSON_LISTEN or QEDACT_CLICKHOUSE_LISTEN; see qedact --help";

fn prompt_formats() -> Vec<Format> {
    vec![openrouter_format::format()]
}

pub fn usage() -> String {
    [prompt_adapter::usage(&prompt_formats()), json_adapter::USAGE.to_string(), clickhouse_adapter::USAGE.to_string()].join("\n\n")
}

pub struct AdapterSettings {
    tls: Option<ServerTls>,
    otlp: Option<otlp_adapter::Settings>,
    prompts: Option<prompt_adapter::Settings>,
    json: Option<json_adapter::Settings>,
    clickhouse: Option<clickhouse_adapter::Settings>,
}

pub struct Adapters {
    otlp: Option<OtlpAdapter>,
    others: Vec<Box<dyn Adapter>>,
}

impl AdapterSettings {
    pub fn from_environment() -> Result<AdapterSettings, String> {
        let tls = ServerTls::from_environment()?;
        let settings = AdapterSettings {
            otlp: otlp_adapter::Settings::from_environment(tls.clone())?,
            tls,
            prompts: prompt_adapter::Settings::from_environment(prompt_formats())?,
            json: json_adapter::Settings::from_environment()?,
            clickhouse: clickhouse_adapter::Settings::from_environment()?,
        };
        if settings.are_all_off() {
            return Err(NOTHING_IS_ON.to_string());
        }
        Ok(settings)
    }

    fn are_all_off(&self) -> bool {
        let is_otlp_off = self.otlp.as_ref().map_or(true, |otlp| otlp.listening.is_off());
        is_otlp_off && self.prompts.is_none() && self.json.is_none() && self.clickhouse.is_none()
    }

    pub fn open(self, metrics: &Metrics) -> Adapters {
        let tls = self.tls.map(|tls| tls.http);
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
        Adapters { otlp: self.otlp.map(|otlp| OtlpAdapter::open(otlp, metrics)), others }
    }
}

impl Adapters {
    pub fn all(&self) -> Vec<&dyn Adapter> {
        let otlp = self.otlp.iter().map(|adapter| adapter as &dyn Adapter);
        otlp.chain(self.others.iter().map(|adapter| adapter.as_ref())).collect()
    }

    pub fn telemetry_sink(&self) -> &dyn TelemetrySink {
        match &self.otlp {
            Some(otlp) => otlp,
            None => &NoTelemetrySink,
        }
    }
}
