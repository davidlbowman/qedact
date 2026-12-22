use findings::Mode;
use service_testing::{serve, service};

use crate::NotesAdapter;

const PORT: u16 = 19395;
const SSN: &str = "536-22-8814";

#[test]
fn redacts_reports_refuses_and_drains() {
    let notes = serve(NotesAdapter { listen: format!("127.0.0.1:{PORT}") }, service("notes", "", Mode::Redact), PORT);
    let post = |note: &[u8]| notes.send("POST", "/notes", &[], note);
    let (status, redacted) = post(format!("SSN {SSN} on file").as_bytes());
    assert!(status == 200 && redacted.contains("on file") && !redacted.contains(SSN), "{redacted}");
    assert!(notes.telemetry.is_only_findings() && !notes.telemetry.holds(SSN));
    assert!(notes.metrics().contains("signal=\"notes\""));
    assert_eq!(post(b"\xff\xfe").0, 400);
    notes.service.lifecycle.start_draining();
    assert_eq!(post(b"hello").0, 503);
}
