mod labels;
mod python_literal;
mod sources;

use cli::{fail, parse_file, workspace_path, Flags};
use evaluation::item::{to_json_lines, Item};
use evaluation::labeled_text::Span;

use crate::sources::{LabeledValue, Record};

const USAGE: &str = "import_corpus --source privy|nemotron|gretel|asq-phi|tamarillo|pii-trace|egemma-secrets|egemma-lookalikes --rows FILE --out DIR [--never-tuned]

Turns a test set someone else made into the evaluation's format. Every third text goes to
DIR/SOURCE-dev.jsonl and the others to DIR/SOURCE-test.jsonl. A label for something qedact doesn't
look for is optional: neither a leak if left nor a false alarm if redacted. SOURCE-all-labels-test.jsonl
holds the test texts with every personal label required, each under the set's own name for it.
With --never-tuned every text is in the test files and there is no dev file.
scripts/fetch-third-party.sh downloads the rows.";

const ONE_IN_DEV: usize = 3;

fn main() {
    let (mut source, mut rows, mut out) = (String::new(), String::new(), String::new());
    let mut never_tuned = false;
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--source" => source = flags.value(&flag),
            "--rows" => rows = flags.value(&flag),
            "--out" => out = flags.value(&flag),
            "--never-tuned" => never_tuned = true,
            _ => flags.unknown(&flag),
        }
    }
    let read = sources::reader(&source).unwrap_or_else(|| fail(USAGE));
    let records = parse_file(&rows, read);
    let unplaced: usize = records.iter().map(|record| record.unplaced).sum();
    let in_dev = |index: usize| !never_tuned && index % ONE_IN_DEV == 0;
    let items = |wanted: &dyn Fn(usize) -> bool, spans: fn(&[LabeledValue]) -> Vec<Span>| -> Vec<Item> {
        records.iter().enumerate().filter(|(index, _)| wanted(*index)).map(|(index, record)| to_item(&source, index, record, spans)).collect()
    };
    let folder = workspace_path(&out);
    if !never_tuned {
        write(&format!("{folder}/{source}-dev.jsonl"), &items(&in_dev, detected_spans));
    }
    write(&format!("{folder}/{source}-test.jsonl"), &items(&|index| !in_dev(index), detected_spans));
    write(&format!("{folder}/{source}-all-labels-test.jsonl"), &items(&|index| !in_dev(index), all_spans));
    if unplaced > 0 {
        println!("{source}: {unplaced} labeled values aren't in their texts and were left out");
    }
}

fn write(path: &str, items: &[Item]) {
    std::fs::write(path, to_json_lines(items)).unwrap_or_else(|error| fail(&format!("{path}: {error}")));
    let required = items.iter().flat_map(|item| &item.spans).filter(|span| !span.optional).count();
    println!("{path}: {} texts, {required} labeled values", items.len());
}

fn to_item(source: &str, index: usize, record: &Record, spans: fn(&[LabeledValue]) -> Vec<Span>) -> Item {
    Item {
        id: format!("{source}-{index:04}"),
        category: record.category.clone(),
        text: record.text.clone(),
        spans: without_nested(spans(&record.values)),
        field: String::new(),
        reviewed: true,
    }
}

fn detected_spans(values: &[LabeledValue]) -> Vec<Span> {
    let personal = values.iter().filter(|value| !labels::NOT_PERSONAL.contains(&value.label.as_str()));
    personal
        .map(|value| match labels::detected_entity(&value.label) {
            Some(entity) => Span::new(value.start, value.end, entity),
            None => Span { optional: true, ..labeled_span(value) },
        })
        .collect()
}

fn all_spans(values: &[LabeledValue]) -> Vec<Span> {
    values.iter().filter(|value| !labels::NOT_PERSONAL.contains(&value.label.as_str())).map(labeled_span).collect()
}

fn labeled_span(value: &LabeledValue) -> Span {
    Span::new(value.start, value.end, &value.label.to_uppercase())
}

fn without_nested(mut spans: Vec<Span>) -> Vec<Span> {
    spans.retain(|span| span.start < span.end);
    spans.sort_by_key(|span| (span.start, std::cmp::Reverse(span.end), span.optional));
    let mut kept: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        if !kept.iter().any(|outer| outer.start <= span.start && span.end <= outer.end && (span.optional || !outer.optional)) {
            kept.push(span);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(label: &str, start: usize, end: usize) -> LabeledValue {
        LabeledValue { label: label.to_string(), start, end }
    }

    #[test]
    fn what_qedact_does_not_look_for_is_optional_and_noise_has_no_label() {
        let spans = detected_spans(&[value("email", 0, 5), value("job", 6, 9), value("string", 10, 12)]);
        assert_eq!(spans.iter().map(|span| (span.entity.as_str(), span.optional)).collect::<Vec<(&str, bool)>>(), [("EMAIL_ADDRESS", false), ("JOB", true)]);
        assert_eq!(all_spans(&[value("job", 6, 9)])[0], Span::new(6, 9, "JOB"));
    }

    #[test]
    fn a_value_inside_a_longer_one_is_counted_once_unless_only_it_is_required() {
        let outer = Span::new(0, 20, "LOCATION");
        let inner = Span::new(5, 9, "LOCATION");
        assert_eq!(without_nested(vec![inner.clone(), outer.clone()]), [outer.clone()]);
        let optional_outer = Span { optional: true, ..outer };
        assert_eq!(without_nested(vec![inner.clone(), optional_outer.clone()]), [optional_outer, inner]);
    }
}
