use crate::*;

const SAMPLE: usize = 6000;
const SHORTEST_CHECKED_FRAGMENT_WORDS: usize = 3;

fn evaluation_categories() -> impl Iterator<Item = &'static evaluation::templates::Category> {
    evaluation::templates::CATEGORIES.iter().chain(evaluation::prompts::CATEGORIES.iter()).chain(evaluation::languages::CATEGORIES.iter()).chain(evaluation::replies::CATEGORIES.iter()).chain(evaluation::secrets::CATEGORIES.iter()).chain(evaluation::chat_secrets::CATEGORIES.iter()).chain(evaluation::chat_secrets::LOOKALIKE_CATEGORIES.iter())
}

fn template_texts() -> Vec<&'static str> {
    families_of(Stage::Forms).iter().flat_map(|weighted| weighted.family.templates.iter().copied()).chain(HEADERS.iter().copied()).chain(VOCABULARY_TEXT.iter().copied()).collect()
}

fn decoy_terms() -> Vec<&'static str> {
    BAIT.iter().chain(FONTS).chain(ALGORITHMS).chain(BRANDS).chain(INFRASTRUCTURE_NAMES).copied().collect()
}

fn evaluation_fragments() -> Vec<String> {
    let mut fragments = Vec::new();
    let templates = evaluation_categories().flat_map(|category| category.templates.iter()).chain(evaluation::templates::LOG_HEADERS.iter());
    for template in templates {
        let mut rest: &str = template;
        while !rest.is_empty() {
            let (fragment, after) = match rest.find(evaluation::templates::SLOT_OPEN) {
                Some(open) => {
                    let after_open = &rest[open..];
                    let close = after_open.find(evaluation::templates::SLOT_CLOSE).map_or(after_open.len(), |close| close + evaluation::templates::SLOT_CLOSE.len_utf8());
                    (&rest[..open], &after_open[close..])
                }
                None => (rest, ""),
            };
            let normalized = fragment.split_whitespace().collect::<Vec<_>>().join(" ");
            if normalized.split(' ').count() >= SHORTEST_CHECKED_FRAGMENT_WORDS {
                fragments.push(normalized.to_lowercase());
            }
            rest = after;
        }
    }
    fragments
}

#[test]
fn no_labeled_value_shares_a_word_with_an_evaluation_or_demo_name() {
    let excluded = Pools::new(Stage::Forms).excluded;
    assert!(excluded.contains("thompson") && excluded.contains("李") && excluded.contains("娜") && excluded.contains("okafor"));
    for example in generate(Stage::Forms, 7, SAMPLE, "check") {
        for span in &example.spans {
            if span.entity != PERSON && span.entity != LOCATION {
                continue;
            }
            for word in name_words(&example.text[span.start..span.end]).into_iter().filter(|word| !STREET_KINDS.iter().chain(MORE_STREET_KINDS).any(|kind| kind.to_lowercase() == *word)) {
                assert!(!excluded.contains(&word), "{} reuses the evaluation's {word:?} in {:?}", example.id, example.text);
            }
        }
    }
}

#[test]
fn no_template_repeats_an_evaluation_template_fragment() {
    let fragments = evaluation_fragments();
    assert!(fragments.len() > 100);
    for template in template_texts() {
        let normalized = template.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        for fragment in &fragments {
            assert!(!normalized.contains(fragment.as_str()), "{template:?} repeats the evaluation's {fragment:?}");
        }
    }
}

#[test]
fn no_template_is_one_of_the_evaluation_replies() {
    let bare = |text: &str| text.to_lowercase().trim_end_matches(['?', '.', '!']).to_string();
    let templates: HashSet<String> = template_texts().into_iter().map(bare).collect();
    let clean = evaluation::replies::CATEGORIES.iter().filter(|category| category.name == "reply_clean");
    let shared: Vec<&str> = clean.flat_map(|category| category.templates.iter().copied()).filter(|reply| templates.contains(&bare(reply))).collect();
    assert!(shared.is_empty(), "{shared:?}");
}

#[test]
fn no_decoy_term_appears_in_an_evaluation_template() {
    let templates: Vec<String> = evaluation_categories().flat_map(|category| category.templates.iter()).map(|template| template.to_lowercase()).collect();
    for term in decoy_terms() {
        let lowered = term.to_lowercase();
        let found = templates.iter().find(|template| template.contains(lowered.as_str()));
        assert!(found.is_none(), "decoy {term:?} appears in the evaluation's {found:?}");
    }
}

#[test]
fn no_decoy_name_appears_in_text_the_evaluation_generates() {
    let words = evaluation_words(Stage::Forms);
    let shared: Vec<&str> = decoy_terms()
        .into_iter()
        .chain(TOOL_NAMES.iter().chain(LIBRARIES).copied())
        .filter(|term| term.to_lowercase().split(|character: char| !character.is_alphanumeric()).next().is_some_and(|name| words.contains(name)))
        .collect();
    assert!(shared.is_empty(), "{shared:?}");
}

#[test]
fn vocabulary_text_uses_no_name_and_no_word_the_evaluation_uses() {
    let examples = generate_from_vocabulary(Stage::Forms, "hodgkin\nthornton\nzymurgy\n##ing\nab\n", 1, 300, "check");
    assert!(examples.iter().any(|example| example.text.to_lowercase().contains("zymurgy")));
    assert!(examples.iter().all(|example| !example.text.to_lowercase().contains("hodgkin") && !example.text.to_lowercase().contains("thornton") && !example.text.contains(SLOT_OPEN)));
}

#[test]
fn spans_lie_on_character_boundaries_and_never_overlap() {
    for example in generate(Stage::Forms, 11, SAMPLE, "check") {
        let mut previous_end = 0;
        for span in &example.spans {
            assert!(span.start < span.end && span.end <= example.text.len(), "{example:?}");
            assert!(example.text.is_char_boundary(span.start) && example.text.is_char_boundary(span.end), "{example:?}");
            assert!(span.start >= previous_end, "{example:?}");
            previous_end = span.end;
        }
    }
}

#[test]
fn whole_texts_in_one_case_keep_their_spans_on_their_values() {
    let example = Example { id: "x".to_string(), family: 0, text: "Call İnci Weiß now".to_string(), spans: vec![Span { start: 5, end: 16, entity: PERSON }] };
    let upper = recased(example.clone(), |text| text.to_uppercase());
    assert_eq!((upper.text.as_str(), &upper.text[upper.spans[0].start..upper.spans[0].end]), ("CALL İNCI WEISS NOW", "İNCI WEISS"));
    let lower = recased(example, |text| text.to_lowercase());
    assert!(lower.text.ends_with(" now") && lower.text[lower.spans[0].end..].starts_with(" now"));
}

#[test]
fn the_same_seed_gives_the_same_examples_and_a_new_seed_new_ones() {
    assert_eq!(generate(Stage::Forms, 3, 200, "a"), generate(Stage::Forms, 3, 200, "a"));
    assert_ne!(generate(Stage::Forms, 3, 200, "a"), generate(Stage::Forms, 4, 200, "a"));
}

#[test]
fn every_family_and_every_script_shows_up() {
    let examples = generate(Stage::Forms, 5, SAMPLE, "check");
    for family in 0..families_of(Stage::Forms).len() {
        assert!(examples.iter().any(|example| example.family == family), "family {family} never drawn");
    }
    let has = |needle: fn(char) -> bool| examples.iter().any(|example| example.spans.iter().any(|span| example.text[span.start..span.end].chars().any(needle)));
    assert!(has(|character| ('\u{0E00}'..='\u{0E7F}').contains(&character)));
    assert!(has(|character| ('\u{0600}'..='\u{06FF}').contains(&character)));
    assert!(has(|character| ('\u{AC00}'..='\u{D7AF}').contains(&character)));
    assert!(has(|character| ('\u{4E00}'..='\u{9FFF}').contains(&character)));
    let negatives = examples.iter().filter(|example| example.spans.is_empty()).count();
    assert!(negatives * 5 > examples.len(), "{negatives} negatives");
}

#[test]
fn json_lines_parse_back_with_the_same_spans() {
    for example in generate(Stage::Forms, 9, 300, "check") {
        let line = to_json_line(&example);
        let value = json::parse(&line).unwrap();
        assert_eq!(value.get("text").and_then(json::Value::as_str), Some(example.text.as_str()));
        assert_eq!(value.get("spans").and_then(json::Value::as_array).map(|spans| spans.len()), Some(example.spans.len()));
    }
}
