use std::collections::BTreeSet;

use json::Value;

fn lookup<'value>(value: &'value Value, path: &[&str]) -> Option<&'value Value> {
    let mut at = value;
    for key in path {
        at = at.get(key)?;
    }
    Some(at)
}

fn number_at(value: &Value, path: &[&str]) -> Option<f64> {
    lookup(value, path).and_then(|found| found.as_f64())
}

fn keys_at(value: &Value, path: &[&str]) -> BTreeSet<String> {
    match lookup(value, path) {
        Some(Value::Object(members)) => members.iter().map(|(key, _)| key.clone()).collect(),
        _ => BTreeSet::new(),
    }
}

fn keys_in_either(before: &Value, after: &Value, section: &str) -> BTreeSet<String> {
    keys_at(before, &[section]).union(&keys_at(after, &[section])).cloned().collect()
}

#[derive(Clone, Copy)]
enum Measure {
    Rate,
    Amount,
}

#[derive(Clone, Copy, PartialEq)]
enum Better {
    Higher,
    Lower,
}

fn print_change(label: &str, before: Option<f64>, after: Option<f64>, measure: Measure, better: Better) {
    let shown = |value: Option<f64>| match (value, measure) {
        (None, _) => "-".to_string(),
        (Some(value), Measure::Rate) => format!("{:.1}%", value * 100.0),
        (Some(value), Measure::Amount) => format!("{:.1}", value),
    };
    let change = match (before, after) {
        (Some(before), Some(after)) => {
            let difference = after - before;
            let (described, negligible) = match measure {
                Measure::Rate => (format!("{:+.1} pp", difference * 100.0), difference.abs() < 0.0005),
                Measure::Amount if before != 0.0 => {
                    (format!("{:+.1}%", difference / before * 100.0), difference.abs() < 1e-9 || (difference / before).abs() < 0.005)
                }
                Measure::Amount => (format!("{:+.1}", difference), difference.abs() < 1e-9),
            };
            if negligible {
                "=".to_string()
            } else {
                let arrow = if difference > 0.0 { "↑" } else { "↓" };
                let verdict = if (difference > 0.0) == (better == Better::Higher) { "better" } else { "worse" };
                format!("{arrow} {described}  {verdict}")
            }
        }
        _ => "new".to_string(),
    };
    println!("  {:<40} {:>9} {:>9}   {}", label, shown(before), shown(after), change);
}

const OVERALL_CHANGES: [(&str, &str, Measure, Better); 11] = [
    ("leak rate", "leak_rate", Measure::Rate, Better::Lower),
    ("  missed", "missed_rate", Measure::Rate, Better::Lower),
    ("  partial", "partial_rate", Measure::Rate, Better::Lower),
    ("character recall", "char_recall", Measure::Rate, Better::Higher),
    ("type accuracy", "type_accuracy", Measure::Rate, Better::Higher),
    ("false alarms per 1000 texts", "false_alarms_per_1000", Measure::Amount, Better::Lower),
    ("  not DATE_TIME", "false_alarms_per_1000_not_date", Measure::Amount, Better::Lower),
    ("  DATE_TIME", "date_false_alarms_per_1000", Measure::Amount, Better::Lower),
    ("negatives with a hit", "negatives_with_hit", Measure::Rate, Better::Lower),
    ("  not DATE_TIME", "negatives_with_hit_not_date", Measure::Rate, Better::Lower),
    ("texts per second", "texts_per_second", Measure::Amount, Better::Higher),
];

pub fn print(path: &str, before: &Value, after: &Value) {
    println!();
    println!("Compared with {path}");
    println!("  {:<40} {:>9} {:>9}", "", "before", "after");
    for (label, key, measure, better) in OVERALL_CHANGES {
        print_change(label, number_at(before, &["overall", key]), number_at(after, &["overall", key]), measure, better);
    }
    for (section, title) in [("by_entity", "leak rate by entity"), ("by_category", "leak rate by category"), ("by_origin", "leak rate by name origin")] {
        println!("  {title}");
        for name in keys_in_either(before, after, section) {
            let values = number_at(after, &[section, &name, "values"]).or_else(|| number_at(before, &[section, &name, "values"])).unwrap_or(0.0);
            if values == 0.0 {
                continue;
            }
            let leak_rate = |summary: &Value| number_at(summary, &[section, &name, "leak_rate"]);
            print_change(&format!("  {name}"), leak_rate(before), leak_rate(after), Measure::Rate, Better::Lower);
        }
    }
    println!("  false alarms per 1000 texts, by category");
    for name in keys_in_either(before, after, "by_category") {
        let alarms = |summary: &Value| number_at(summary, &["by_category", &name, "false_alarms_per_1000"]);
        print_change(&format!("  {name}"), alarms(before), alarms(after), Measure::Amount, Better::Lower);
    }
    println!("  false alarms per 1000 texts, by hit entity");
    for name in keys_in_either(before, after, "false_alarms") {
        let alarms = |summary: &Value| number_at(summary, &["false_alarms", &name, "per_1000"]).or(Some(0.0));
        print_change(&format!("  {name}"), alarms(before), alarms(after), Measure::Amount, Better::Lower);
    }
}
