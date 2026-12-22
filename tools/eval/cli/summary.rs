use evaluation::score::{per_thousand, Counts, Score};
use json::Value;

use crate::{Detections, Options};

fn decimal(value: f64) -> Value {
    Value::Number(format!("{:.4}", value))
}

fn whole(count: usize) -> Value {
    Value::Number(count.to_string())
}

fn object(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
}

fn counts_members(counts: &Counts) -> Vec<(&'static str, Value)> {
    vec![
        ("values", whole(counts.values)),
        ("leak_rate", decimal(counts.leak_rate())),
        ("missed_rate", decimal(counts.missed_rate())),
        ("partial_rate", decimal(counts.partial_rate())),
        ("char_recall", decimal(counts.character_recall())),
        ("type_accuracy", decimal(counts.type_accuracy())),
    ]
}

pub fn summarize(options: &Options, detections: &Detections, score: &Score) -> Value {
    let date_alarms = score.date_alarm_count();
    let mut overall = counts_members(&score.overall);
    overall.extend(vec![
        ("false_alarms_per_1000", decimal(score.per_thousand_texts(score.alarm_count))),
        ("false_alarms_per_1000_not_date", decimal(score.per_thousand_texts(score.alarm_count - date_alarms))),
        ("date_false_alarms_per_1000", decimal(score.per_thousand_texts(date_alarms))),
        ("negatives_with_hit", decimal(score.share_of_negatives(score.negatives_hit))),
        ("negatives_with_hit_not_date", decimal(score.share_of_negatives(score.negatives_hit_not_date))),
        ("texts_per_second", detections.texts_per_second.map(decimal).unwrap_or(Value::Null)),
    ]);
    let by_entity = score.by_entity.iter().map(|(entity, counts)| (entity.clone(), object(counts_members(counts)))).collect();
    let mut by_category = Vec::new();
    for (category, texts) in &score.category_texts {
        let (counts, alarms) = score.category(category);
        let mut members = vec![("texts", whole(*texts))];
        members.extend(counts_members(&counts));
        members.push(("false_alarms_per_1000", decimal(per_thousand(alarms, *texts))));
        by_category.push((category.clone(), object(members)));
    }
    let by_name_origin = score.by_name_origin.iter().map(|(origin, counts)| (origin.clone(), object(counts_members(counts)))).collect();
    let mut false_alarms = Vec::new();
    for (entity, hits) in &score.alarms_by_entity {
        let negatives_hit = score.negatives_hit_by_entity.get(entity).copied().unwrap_or(0);
        false_alarms.push((
            entity.clone(),
            object(vec![
                ("hits", whole(*hits)),
                ("per_1000", decimal(score.per_thousand_texts(*hits))),
                ("negatives_with", decimal(score.share_of_negatives(negatives_hit))),
            ]),
        ));
    }
    object(vec![
        ("corpus", Value::String(options.corpus.clone())),
        ("policy", if options.spans.is_some() { Value::Null } else { Value::String(options.policy.clone()) }),
        ("models", Value::Array(detections.system.iter().cloned().map(Value::String).collect())),
        ("category", options.category.clone().map(Value::String).unwrap_or(Value::Null)),
        ("read_all", Value::Bool(options.read_all)),
        ("warmup", options.warmup.clone().map(Value::String).unwrap_or(Value::Null)),
        ("texts", whole(score.texts)),
        ("negatives", whole(score.negatives)),
        ("overall", object(overall)),
        ("by_entity", Value::Object(by_entity)),
        ("by_category", Value::Object(by_category)),
        ("by_origin", Value::Object(by_name_origin)),
        ("false_alarms", Value::Object(false_alarms)),
    ])
}

fn holds_only_plain_values(value: &Value) -> bool {
    match value {
        Value::Object(members) => members.iter().all(|(_, member)| !matches!(member, Value::Object(_) | Value::Array(_))),
        _ => true,
    }
}

pub fn pretty_json(value: &Value) -> String {
    let mut written = String::new();
    write_pretty_json(&mut written, value, 0);
    written.push('\n');
    written
}

fn write_pretty_json(written: &mut String, value: &Value, depth: usize) {
    match value {
        Value::Object(members) if !holds_only_plain_values(value) => {
            written.push_str("{\n");
            for (index, (key, member)) in members.iter().enumerate() {
                written.push_str(&"  ".repeat(depth + 1));
                json::write_string(written, key);
                written.push_str(": ");
                write_pretty_json(written, member, depth + 1);
                if index + 1 < members.len() {
                    written.push(',');
                }
                written.push('\n');
            }
            written.push_str(&"  ".repeat(depth));
            written.push('}');
        }
        _ => json::write(written, value),
    }
}
