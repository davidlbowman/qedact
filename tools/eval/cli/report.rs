use engine::Hit;
use evaluation::item::Item;
use evaluation::labeled_text::one_line;
use evaluation::score::{per_thousand, Counts, Score};

use crate::{evenly_spaced_sample, Detections, Options};

const CONTEXT_BYTES_AROUND_A_MISS: usize = 80;

fn percent(fraction: f64) -> String {
    format!("{:5.1}%", fraction * 100.0)
}

fn percent_or_dash(counts: &Counts, rate: fn(&Counts) -> f64) -> String {
    if counts.values == 0 {
        "     -".to_string()
    } else {
        percent(rate(counts))
    }
}

pub fn print(options: &Options, detections: &Detections, score: &Score) {
    let overall = &score.overall;
    if options.spans.is_some() {
        println!("{} detection on {}", detections.system.join(" + "), options.corpus);
    } else {
        println!("QEDact detection on {}", options.corpus);
        println!("policy {}, models {}", options.policy, detections.system.join(" + "));
    }
    if let Some(category) = &options.category {
        println!("category {category}");
    }
    if options.read_all {
        println!("every text read by the models: template cache and gate off");
    }
    if let Some(warmup) = &options.warmup {
        println!("warmed up on {warmup}");
    }
    println!(
        "{} texts ({} with PHI, {} negative), {} labeled values",
        score.texts,
        score.texts - score.negatives,
        score.negatives,
        overall.values
    );
    println!();
    println!("  leak rate            {}   {} of {} values not fully redacted", percent(overall.leak_rate()), overall.partial + overall.missed, overall.values);
    println!("    missed outright    {}", percent(overall.missed_rate()));
    println!("    partly covered     {}", percent(overall.partial_rate()));
    println!("  character recall     {}", percent(overall.character_recall()));
    println!("  type accuracy        {}   of fully covered values", percent(overall.type_accuracy()));
    let date_alarms = score.date_alarm_count();
    println!(
        "  false alarms         {:6.1} per 1000 texts   ({:.1} of them DATE_TIME, {:.1} the rest)",
        score.per_thousand_texts(score.alarm_count),
        score.per_thousand_texts(date_alarms),
        score.per_thousand_texts(score.alarm_count - date_alarms)
    );
    println!(
        "  negatives with a hit {}   {}, not counting DATE_TIME",
        percent(score.share_of_negatives(score.negatives_hit)),
        percent(score.share_of_negatives(score.negatives_hit_not_date)).trim()
    );
    match (detections.texts_per_second, detections.detection_seconds) {
        (Some(texts_per_second), Some(seconds)) => println!(
            "  throughput           {:6.1} texts/s   ({} texts in {:.1} s of detection; models loaded in {:.1} s)",
            texts_per_second, score.texts, seconds, detections.load_seconds
        ),
        (Some(texts_per_second), None) => println!("  throughput           {:6.1} texts/s   as the system's run measured it", texts_per_second),
        (None, _) => {}
    }
    print_by_entity(score);
    print_by_category(score);
    print_by_name_origin(score);
    print_false_alarms(score);
    print_confusion(score);
}

fn print_by_entity(score: &Score) {
    println!();
    println!("  {:<32} {:>6} {:>7} {:>7} {:>7} {:>8} {:>7}", "by entity", "values", "leak", "missed", "partial", "chars", "type ok");
    let mut entities: Vec<(&String, &Counts)> = score.by_entity.iter().collect();
    entities.sort_by(|left, right| right.1.values.cmp(&left.1.values).then(left.0.cmp(right.0)));
    for (entity, counts) in entities {
        println!(
            "  {:<32} {:>6} {:>7} {:>7} {:>7} {:>8} {:>7}",
            entity,
            counts.values,
            percent(counts.leak_rate()),
            percent(counts.missed_rate()),
            percent(counts.partial_rate()),
            percent(counts.character_recall()),
            percent(counts.type_accuracy())
        );
    }
}

fn print_by_category(score: &Score) {
    println!();
    println!("  {:<32} {:>6} {:>6} {:>7} {:>7} {:>8} {:>12}", "by category", "texts", "values", "leak", "partial", "chars", "alarms/1000");
    for (category, texts) in &score.category_texts {
        let (counts, alarms) = score.category(category);
        println!(
            "  {:<32} {:>6} {:>6} {:>7} {:>7} {:>8} {:>12.1}",
            category,
            texts,
            counts.values,
            percent_or_dash(&counts, Counts::leak_rate),
            percent_or_dash(&counts, Counts::partial_rate),
            percent_or_dash(&counts, Counts::character_recall),
            per_thousand(alarms, *texts)
        );
    }
}

fn print_by_name_origin(score: &Score) {
    if score.by_name_origin.is_empty() {
        return;
    }
    println!();
    println!("  {:<32} {:>6} {:>7} {:>7} {:>8}", "names by origin", "values", "leak", "partial", "chars");
    for (origin, counts) in &score.by_name_origin {
        println!(
            "  {:<32} {:>6} {:>7} {:>7} {:>8}",
            origin,
            counts.values,
            percent(counts.leak_rate()),
            percent(counts.partial_rate()),
            percent(counts.character_recall())
        );
    }
}

fn print_false_alarms(score: &Score) {
    println!();
    println!("  {:<32} {:>8} {:>12} {:>16}", "false alarms by hit entity", "hits", "per 1000", "negatives with");
    let mut alarms: Vec<(&String, &usize)> = score.alarms_by_entity.iter().collect();
    alarms.sort_by(|left, right| right.1.cmp(left.1).then(left.0.cmp(right.0)));
    for (entity, hits) in alarms {
        let negatives_hit = score.negatives_hit_by_entity.get(entity).copied().unwrap_or(0);
        println!(
            "  {:<32} {:>8} {:>12.1} {:>16}",
            entity,
            hits,
            score.per_thousand_texts(*hits),
            percent(score.share_of_negatives(negatives_hit))
        );
    }
}

fn print_confusion(score: &Score) {
    if score.confusion.is_empty() {
        return;
    }
    println!();
    println!("  covered under another entity (label -> hit)");
    let mut pairs: Vec<(&(String, String), &usize)> = score.confusion.iter().collect();
    pairs.sort_by(|left, right| right.1.cmp(left.1));
    for ((label, hit), count) in pairs.into_iter().take(12) {
        println!("    {:<30} -> {:<30} {:>5}", label, hit, count);
    }
}

fn marked_in_context(text: &str, start: usize, end: usize) -> String {
    let mut from = start.saturating_sub(CONTEXT_BYTES_AROUND_A_MISS);
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (end + CONTEXT_BYTES_AROUND_A_MISS).min(text.len());
    while !text.is_char_boundary(to) {
        to += 1;
    }
    format!(
        "{}{}⟦{}⟧{}{}",
        if from > 0 { "…" } else { "" },
        one_line(&text[from..start]),
        one_line(&text[start..end]),
        one_line(&text[end..to]),
        if to < text.len() { "…" } else { "" }
    )
}

pub fn print_misses(score: &Score, items: &[Item], hits_by_item: &[Vec<Hit>], count: usize) {
    println!();
    println!("Sample leaks ({} of {}):", count.min(score.misses.len()), score.misses.len());
    for miss in evenly_spaced_sample(&score.misses, count) {
        let item = &items[miss.item];
        let span = &item.spans[miss.span];
        println!("  [{}] {} {}: {}", item.id, span.entity, miss.outcome.name(), marked_in_context(&item.text, span.start, span.end));
        let nearby: Vec<String> = hits_by_item[miss.item]
            .iter()
            .filter(|hit| hit.start < span.end + CONTEXT_BYTES_AROUND_A_MISS && hit.end + CONTEXT_BYTES_AROUND_A_MISS > span.start)
            .map(|hit| format!("{:?} {} {:.2} {}", &item.text[hit.start..hit.end], hit.entity, hit.score, hit.detector))
            .collect();
        if !nearby.is_empty() {
            println!("      hits nearby: {}", nearby.join("; "));
        }
    }
    println!();
    println!("Sample false alarms ({} of {}):", count.min(score.alarms.len()), score.alarms.len());
    for alarm in evenly_spaced_sample(&score.alarms, count) {
        let item = &items[alarm.item];
        let hit = &alarm.hit;
        println!("  [{}] {} {:.2} {}: {}", item.id, hit.entity, hit.score, hit.detector, marked_in_context(&item.text, hit.start, hit.end));
    }
}
