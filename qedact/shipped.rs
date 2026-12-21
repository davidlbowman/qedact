//! The policy qedact ships with, built in so that its tests check it.

#[cfg(test)]
pub(crate) const SHIPPED: &str = include_str!("qedact.toml");

#[cfg(test)]
mod tests {
    use super::SHIPPED;
    use engine::{Detector, Policy};

    #[test]
    fn the_shipped_policy_parses_and_matches() {
        let policy = Policy::parse(SHIPPED).unwrap();
        for key in [
            "patient.mrn",
            "patient",
            "enduser.id",
            "client.address",
            "user.email",
            "http.request.header.authorization",
            "http.request.header.x-patient-id",
            "insurance.member_id",
            "dob",
            "user.home_address",
            "address",
            "Patient_Name",
        ] {
            assert!(policy.redacts_key(key), "{key} should be redacted");
        }
        for key in [
            "service.name",
            "http.route",
            "url.path",
            "db.query.text",
            "exception.message",
            "http.request.method",
            "db.system.name",
            "server.address",
            "gen_ai.usage.input_tokens",
        ] {
            assert!(!policy.redacts_key(key), "{key} should be scanned, not redacted");
        }
        assert!(policy.skips_key("service.name"));
        assert!(!policy.skips_key("http.request.method"));
        assert!(!policy.accepts("URL", 0.5));
        assert!(policy.accepts("URL", 0.6));
        assert!(policy.accepts("PERSON", 0.5));
        assert!(!policy.accepts("ORGANIZATION", 1.0));
        assert!(policy.accepts_in_key("EMAIL_ADDRESS"));
        assert!(!policy.accepts_in_key("PERSON"));
        assert_eq!(policy.models.len(), 2);
    }

    #[test]
    fn patterns_alone_find_shapes() {
        let policy = Policy::parse(SHIPPED).unwrap();
        let detector = Detector::patterns_only(10);
        let texts = vec!["ssn 536-22-8814 and jane@example.org".to_string(), "ok".to_string()];
        let (hits, stats) = detector.analyze(&texts, &policy);
        let entities: Vec<&str> = hits[0].iter().map(|h| h.entity.as_str()).collect();
        assert!(entities.contains(&"US_SSN") && entities.contains(&"EMAIL_ADDRESS"), "{entities:?}");
        assert!(hits[1].is_empty());
        assert_eq!(stats.analyzed, 1);
        let (_, stats) = detector.analyze(&texts, &policy);
        assert_eq!(stats.cached, 1);
    }
}
