use hits::Hit;

pub fn hit_on(text: &str, value: &str, entity: &str, score: f64) -> Hit {
    let start = text.find(value).unwrap();
    Hit { start, end: start + value.len(), entity: entity.to_string(), score, detector: "model".to_string() }
}
