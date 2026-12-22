use std::time::Duration;

use findings::Mode;

pub struct Configuration {
    pub otlp: otlp_adapter::Settings,
    pub prompts: Option<openrouter_adapter::Settings>,
    pub mode: Mode,
    pub policy_path: String,
    pub codeowners_path: Option<String>,
    pub models_folder: String,
    pub cache_size: usize,
    pub sends_finding_logs: bool,
    pub instance: String,
    pub metrics_interval: Option<Duration>,
    pub health_listen: String,
    pub policy_reload_interval: Option<Duration>,
    pub shutdown_timeout: Duration,
}

pub const DEFAULT_HEALTH_LISTEN: &str = "127.0.0.1:13133";

pub fn policy_path() -> String {
    settings::text_or("QEDACT_POLICY", "/etc/qedact/qedact.toml")
}

impl Configuration {
    pub fn from_environment() -> Result<Configuration, String> {
        Ok(Configuration {
            otlp: otlp_adapter::Settings::from_environment()?,
            prompts: openrouter_adapter::Settings::from_environment()?,
            mode: mode()?,
            policy_path: policy_path(),
            codeowners_path: settings::text("QEDACT_CODEOWNERS"),
            models_folder: settings::text_or("QEDACT_MODELS", "/models"),
            cache_size: settings::number("QEDACT_CACHE", 100_000)?,
            sends_finding_logs: settings::text("QEDACT_NO_FINDING_LOGS").is_none(),
            instance: settings::text_or("HOSTNAME", "qedact"),
            metrics_interval: settings::seconds_or_off("QEDACT_METRICS_INTERVAL", Some(Duration::from_secs(15)))?,
            health_listen: settings::text_or("QEDACT_HEALTH_LISTEN", DEFAULT_HEALTH_LISTEN),
            policy_reload_interval: settings::seconds_or_off("QEDACT_POLICY_RELOAD", Some(Duration::from_secs(10)))?,
            shutdown_timeout: settings::seconds("QEDACT_SHUTDOWN_TIMEOUT", Duration::from_secs(10))?,
        })
    }
}

fn mode() -> Result<Mode, String> {
    match settings::text_or("QEDACT_MODE", "redact").as_str() {
        "redact" => Ok(Mode::Redact),
        "flag" => Ok(Mode::Flag),
        _ => Err("QEDACT_MODE must be redact or flag".to_string()),
    }
}
