pub mod incoming;
pub mod lifecycle;
pub mod listener;
pub mod metrics;
pub mod outgoing;

use std::time::Instant;

use detection::{Detection, Reload};
use engine::Stats;
use findings::owners::Owner;
use findings::{FindingKey, Findings, Mode};
use http::{Request, Response};
use otlp::Signal;
use telemetry::identity;
use telemetry::log::{self, Field};
use telemetry::metrics::Metrics;

use lifecycle::Lifecycle;
use metrics::{
    DETECTION_DURATION, DETECTOR_CACHE_HITS, DETECTOR_GATE_SKIPS, DETECTOR_MODEL_READS, DETECTOR_TEMPLATE_REUSES, DETECTOR_TEXTS, FINDINGS, POLICY_RELOADS,
    REDACTIONS, SLOT_INFERRED, STRICT_REDACTED,
};

const PROMETHEUS_TEXT_FORMAT: &str = "text/plain; version=0.0.4; charset=utf-8";

pub trait TelemetrySink: Sync {
    fn send(&self, signal: Signal, request: &[u8], metrics: &Metrics);
}

pub struct NoTelemetrySink;

impl TelemetrySink for NoTelemetrySink {
    fn send(&self, _: Signal, _: &[u8], _: &Metrics) {}
}

pub trait Adapter: Sync {
    fn status(&self) -> Vec<(&'static str, Field<'_>)>;

    fn serve(&self, service: &Service, sink: &dyn TelemetrySink);

    fn wait_until_sent(&self, _deadline: Instant) -> usize {
        0
    }

    fn keeps_unsent_on_disk(&self) -> bool {
        false
    }
}

pub struct Service {
    pub mode: Mode,
    pub detection: Detection,
    pub metrics: Metrics,
    pub lifecycle: Lifecycle,
    pub instance: String,
    pub sends_finding_logs: bool,
}

impl Service {
    pub fn owner_of(&self, key: &FindingKey) -> Option<Owner> {
        self.detection.owner_of(&key.service, &key.redacted_code_location)
    }

    pub fn record_detection(&self, signal: &str, findings: &Findings, stats: &Stats) {
        let metrics = &self.metrics;
        metrics.record_duration(&DETECTION_DURATION, &[("signal", signal)], stats.elapsed);
        metrics.add(&DETECTOR_TEXTS, &[], (stats.cached + stats.analyzed) as f64);
        metrics.add(&DETECTOR_CACHE_HITS, &[], stats.cached as f64);
        metrics.add(&DETECTOR_MODEL_READS, &[], stats.read_by_models as f64);
        metrics.add(&DETECTOR_TEMPLATE_REUSES, &[], stats.reused_from_template as f64);
        metrics.add(&DETECTOR_GATE_SKIPS, &[], stats.skipped_by_gate as f64);
        metrics.add(&SLOT_INFERRED, &[], stats.inferred_from_slots as f64);
        metrics.add(&STRICT_REDACTED, &[], stats.redacted_by_strict as f64);
        for (key, finding) in findings {
            let team = self.owner_of(key).map(|owner| owner.team).unwrap_or_default();
            metrics.add(&FINDINGS, &[("entity", &key.entity), ("service", &key.service), ("team", &team), ("signal", key.signal)], finding.count as f64);
        }
        if self.mode.redacts() {
            metrics.add(&REDACTIONS, &[], findings::values_redacted(findings) as f64);
        }
    }

    pub fn report(&self, findings: &Findings, sink: &dyn TelemetrySink) {
        if findings.is_empty() {
            return;
        }
        let owners: Vec<Option<Owner>> = findings.keys().map(|key| self.owner_of(key)).collect();
        for ((key, finding), owner) in findings.iter().zip(&owners) {
            let team = owner.as_ref().map_or("", |owner| owner.team.as_str());
            log::warn(
                key.action.verb(),
                &[
                    ("finding", Field::Flag(true)),
                    ("entity", Field::Text(&key.entity)),
                    ("field", Field::Text(&key.field)),
                    ("detector", Field::Text(&key.detector)),
                    ("service", Field::Text(&key.service)),
                    ("code", Field::Text(&key.redacted_code_location)),
                    ("team", Field::Text(team)),
                    ("count", Field::Number(finding.count)),
                    ("trace_id", Field::Text(&finding.first_trace_id)),
                ],
            );
        }
        if self.sends_finding_logs {
            let request = findings::export::export_request(findings, &owners, &self.instance, log::now_nanos());
            sink.send(Signal::Logs, &request, &self.metrics);
        }
    }

    pub fn push_metrics(&self, sink: &dyn TelemetrySink) {
        let request = self.metrics.otlp_request(&identity::resource(&self.instance), &identity::scope(), log::now_nanos());
        sink.send(Signal::Metrics, &request, &self.metrics);
    }

    pub fn reload_policy(&self, trigger: &str) {
        match self.detection.reload_if_changed() {
            Reload::Unchanged | Reload::StillRefused => {
                if trigger == "SIGHUP" {
                    log::info("the policy is unchanged", &[("trigger", Field::Text(trigger))]);
                }
            }
            Reload::Applied { models_reloaded } => {
                log::info("policy reloaded", &[("trigger", Field::Text(trigger)), ("models_reloaded", Field::Flag(models_reloaded))]);
                self.metrics.add(&POLICY_RELOADS, &[("outcome", "applied")], 1.0);
            }
            Reload::Refused(error) => {
                log::error("kept the running policy; the changed one is refused", &[("trigger", Field::Text(trigger)), ("error", Field::Text(&error))]);
                self.metrics.add(&POLICY_RELOADS, &[("outcome", "refused")], 1.0);
            }
        }
    }

    pub fn answer_health(&self, path: &str) -> Option<Response> {
        match path {
            "/healthz" => Some(Response::text(200, "ok")),
            "/readyz" if self.lifecycle.is_draining() => Some(Response::text(503, "draining")),
            "/readyz" => Some(Response::text(200, "ok")),
            _ => None,
        }
    }

    pub fn answer_health_listener(&self, request: &Request) -> Response {
        if let Some(answer) = self.answer_health(request.path()) {
            return answer;
        }
        match request.path() {
            "/metrics" => Response::new(200, PROMETHEUS_TEXT_FORMAT, self.metrics.prometheus_text().into_bytes()),
            _ => Response::text(404, "health checks and metrics only"),
        }
    }
}
