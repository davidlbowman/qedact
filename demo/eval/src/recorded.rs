use std::collections::BTreeMap;

use engine::Hit;
use json::Value;

use crate::corpus::Item;

pub struct RecordedDetections {
    pub system: String,
    pub texts_per_second: Option<f64>,
    hits_by_id: BTreeMap<String, Vec<Hit>>,
}

impl RecordedDetections {
    pub fn parse(lines: &str) -> Result<RecordedDetections, String> {
        let mut system = None;
        let mut texts_per_second = None;
        let mut hits_by_id = BTreeMap::new();
        for (line_index, line) in lines.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let at_line = |error: String| format!("line {}: {error}", line_index + 1);
            let record = json::parse(line).map_err(|error| at_line(format!("bad JSON: {error:?}")))?;
            if let Some(name) = record.get("system").and_then(|value| value.as_str()) {
                system = Some(name.to_string());
                texts_per_second = record.get("texts_per_second").and_then(|value| value.as_f64());
                continue;
            }
            let id = record.get("id").and_then(|value| value.as_str()).ok_or_else(|| at_line("missing id".to_string()))?;
            let hits = parse_hits(&record).map_err(at_line)?;
            if hits_by_id.insert(id.to_string(), hits).is_some() {
                return Err(at_line(format!("{id} appears twice")));
            }
        }
        let system = system.ok_or("no line names the system that made the detections")?;
        Ok(RecordedDetections { system, texts_per_second, hits_by_id })
    }

    pub fn hits_for(&self, item: &Item) -> Result<Vec<Hit>, String> {
        let hits = self.hits_by_id.get(&item.id).ok_or_else(|| format!("{} has no detections recorded", item.id))?;
        for hit in hits {
            let fits = hit.start < hit.end && hit.end <= item.text.len() && item.text.is_char_boundary(hit.start) && item.text.is_char_boundary(hit.end);
            if !fits {
                return Err(format!("{}: hit {}..{} doesn't fit its text", item.id, hit.start, hit.end));
            }
        }
        Ok(hits.iter().map(|hit| Hit { detector: self.system.clone(), ..hit.clone() }).collect())
    }
}

fn parse_hits(record: &Value) -> Result<Vec<Hit>, String> {
    let mut hits = Vec::new();
    for hit in record.get("hits").and_then(|value| value.as_array()).ok_or("missing hits")? {
        let offset = |key: &str| hit.get(key).and_then(|value| value.as_u64()).map(|value| value as usize).ok_or(format!("hit without {key}"));
        hits.push(Hit {
            start: offset("start")?,
            end: offset("end")?,
            entity: hit.get("entity").and_then(|value| value.as_str()).unwrap_or("REDACTED").to_string(),
            score: hit.get("score").and_then(|value| value.as_f64()).unwrap_or(1.0),
            detector: String::new(),
        });
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::RecordedDetections;
    use crate::corpus::from_json;

    const ITEM: &str = r#"{"id":"a","category":"printf","text":"call Ana Díaz","spans":[{"start":5,"end":14,"entity":"PERSON"}]}"#;

    #[test]
    fn reads_the_system_line_and_each_text_hits() {
        let recorded = RecordedDetections::parse(
            "{\"system\":\"presidio\",\"texts_per_second\":12.5}\n{\"id\":\"a\",\"hits\":[{\"start\":5,\"end\":14,\"entity\":\"PERSON\",\"score\":0.85}]}\n",
        )
        .unwrap();
        assert_eq!(recorded.system, "presidio");
        assert_eq!(recorded.texts_per_second, Some(12.5));
        let hits = recorded.hits_for(&from_json(ITEM).unwrap()).unwrap();
        assert_eq!((hits[0].start, hits[0].end, hits[0].entity.as_str(), hits[0].detector.as_str()), (5, 14, "PERSON", "presidio"));
    }

    #[test]
    fn untyped_hits_count_as_redacted() {
        let recorded = RecordedDetections::parse("{\"system\":\"collector\"}\n{\"id\":\"a\",\"hits\":[{\"start\":5,\"end\":8}]}").unwrap();
        assert_eq!(recorded.hits_for(&from_json(ITEM).unwrap()).unwrap()[0].entity, "REDACTED");
    }

    #[test]
    fn refuses_missing_texts_offsets_inside_a_character_and_a_missing_system() {
        let item = from_json(ITEM).unwrap();
        let without_item = RecordedDetections::parse("{\"system\":\"x\"}\n{\"id\":\"b\",\"hits\":[]}").unwrap();
        assert!(without_item.hits_for(&item).is_err());
        let inside_a_character = RecordedDetections::parse("{\"system\":\"x\"}\n{\"id\":\"a\",\"hits\":[{\"start\":5,\"end\":11}]}").unwrap();
        assert!(inside_a_character.hits_for(&item).is_err());
        assert!(RecordedDetections::parse("{\"id\":\"a\",\"hits\":[]}").is_err());
    }
}
