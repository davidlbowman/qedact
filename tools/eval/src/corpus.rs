use random::SplitMix64;

use crate::attacks::attack_all;
use crate::attributes::{self, FIELD_SEPARATOR};
use crate::chat_secrets;
use crate::filler::Filler;
use crate::item::Item;
use crate::labeled_text::{LabeledText, Span};
use crate::languages;
use crate::prompts;
use crate::replies;
use crate::secrets;
use crate::templates::{self, Category};
use crate::tool_definitions;

const ATTACKED_OF_EACH: usize = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Split {
    Dev,
    Test,
    HeldOut,
}

impl Split {
    pub fn name(self) -> &'static str {
        match self {
            Split::Dev => "dev",
            Split::Test => "test",
            Split::HeldOut => "held-out",
        }
    }
}

pub fn is_held_out_of_dev(index: usize) -> bool {
    index % 4 == 3
}

fn usable_templates(category: &Category, split: Split) -> Vec<&'static str> {
    category
        .templates
        .iter()
        .enumerate()
        .filter(|(index, _)| split != Split::Dev || !is_held_out_of_dev(*index))
        .map(|(_, template)| *template)
        .collect()
}

fn category_seed(split_seed: u64, category_number: u64) -> u64 {
    SplitMix64::new(split_seed ^ category_number.wrapping_mul(0xD6E8_FEB8_6659_FD93)).next_u64()
}

pub fn generate(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(templates::CATEGORIES, split, seed, total)
}

pub fn generate_prompts(split: Split, seed: u64, total: usize) -> Vec<Item> {
    let items = generate_from(prompts::CATEGORIES, split, seed, total);
    items.into_iter().map(|item| Item { field: prompts::field_for(&item.category).to_string(), ..item }).collect()
}

pub fn generate_attributes(split: Split, seed: u64, total: usize) -> Vec<Item> {
    let items = generate_from(attributes::CATEGORIES, split, seed, total);
    items.into_iter().map(split_off_field).map(|item| Item { field: attributes::field_for(&item.field), ..item }).collect()
}

pub fn generate_tool_definitions(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(tool_definitions::CATEGORIES, split, seed, total).into_iter().map(split_off_field).collect()
}

pub fn generate_languages(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(languages::CATEGORIES, split, seed, total)
}

pub fn generate_replies(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(replies::CATEGORIES, split, seed, total)
}

pub fn generate_secrets(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(secrets::CATEGORIES, split, seed, total)
}

pub fn generate_chat_secrets(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(chat_secrets::CATEGORIES, split, seed, total)
}

pub fn generate_lookalikes(split: Split, seed: u64, total: usize) -> Vec<Item> {
    generate_from(chat_secrets::LOOKALIKE_CATEGORIES, split, seed, total)
}

pub fn generate_attacks(split: Split, seed: u64, texts_per_attack: usize) -> Vec<Item> {
    let half = texts_per_attack * ATTACKED_OF_EACH;
    let mut items = generate(split, seed, half);
    items.extend(generate_prompts(split, seed + 1, half));
    attack_all(&items, seed + 2, texts_per_attack)
}

fn split_off_field(item: Item) -> Item {
    let (field, text) = item.text.split_once(FIELD_SEPARATOR).unwrap_or_else(|| panic!("{} names no field", item.id));
    let offset = field.len() + FIELD_SEPARATOR.len();
    let spans = item.spans.iter().map(|span| Span { start: span.start - offset, end: span.end - offset, ..span.clone() }).collect();
    Item { field: field.to_string(), text: text.to_string(), spans, ..item }
}

fn generate_from(categories: &[Category], split: Split, seed: u64, total: usize) -> Vec<Item> {
    let mut items = Vec::new();
    let total_weight: u64 = categories.iter().map(|category| category.weight).sum();
    for (category_index, category) in categories.iter().enumerate() {
        let count = (total as u64 * category.weight / total_weight) as usize;
        let mut random = SplitMix64::new(category_seed(seed, category_index as u64 + 1));
        let templates = usable_templates(category, split);
        for index in 0..count {
            let template = *random.pick(&templates);
            let mut filler = Filler::new(&mut random, split);
            let mut text = LabeledText::default();
            if filler.random.percent_chance(category.log_header_percent) {
                let header = filler.format_index(templates::LOG_HEADERS.len());
                filler.fill(templates::LOG_HEADERS[header], &mut text);
            }
            filler.fill(template, &mut text);
            items.push(Item {
                id: format!("{}-{}-{:04}", split.name(), category.name, index),
                category: category.name.to_string(),
                text: text.text,
                spans: text.spans,
                field: String::new(),
                reviewed: true,
            });
        }
    }
    items
}

pub fn generate_stream(split: Split, seed: u64, total: usize) -> Vec<Item> {
    let mut items: Vec<Item> = generate(split, seed, total)
        .into_iter()
        .map(|item| Item { id: format!("stream-{}", item.id), ..item })
        .collect();
    SplitMix64::new(seed).shuffle(&mut items);
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{from_json, to_json};

    fn render(template: &str, seed: u64, split: Split) -> LabeledText {
        let mut random = SplitMix64::new(seed);
        let mut filler = Filler::new(&mut random, split);
        let mut text = LabeledText::default();
        filler.fill(template, &mut text);
        text
    }

    #[test]
    fn slots_are_labeled_exactly() {
        let rendered = render("pt ‹name› dob ‹dob_iso›, again ‹name›; ‹uuid›", 7, Split::Test);
        let spans = &rendered.spans;
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].entity, "PERSON");
        assert_eq!(spans[1].entity, "DATE_TIME");
        assert_eq!(&rendered.text[spans[0].start..spans[0].end], &rendered.text[spans[2].start..spans[2].end]);
        assert!(rendered.text.starts_with("pt "));
    }

    #[test]
    fn the_corpus_is_a_function_of_its_seed() {
        let first = generate(Split::Dev, 11, 120);
        let second = generate(Split::Dev, 11, 120);
        assert_eq!(first.len(), second.len());
        for (one, other) in first.iter().zip(second.iter()) {
            assert_eq!(to_json(one), to_json(other));
            let read_back = from_json(&to_json(one)).unwrap();
            assert_eq!(read_back.spans, one.spans);
            assert_eq!(read_back.text, one.text);
        }
    }

    #[test]
    fn only_negative_categories_have_no_labels() {
        let attributes = generate_attributes(Split::Test, 5, 400);
        let tool_definitions = generate_tool_definitions(Split::Test, 5, 400);
        assert!(attributes.iter().chain(&tool_definitions).all(|item| !item.field.is_empty() && !item.text.is_empty()));
        for item in generate(Split::Test, 5, 400).into_iter().chain(attributes).chain(tool_definitions).chain(generate_secrets(Split::Test, 5, 400)).chain(generate_chat_secrets(Split::Test, 5, 400)).chain(generate_lookalikes(Split::Test, 5, 400)) {
            if item.category.starts_with("neg_") {
                assert!(item.spans.is_empty(), "{} has labels", item.id);
            } else {
                assert!(item.spans.iter().any(|span| !span.optional), "{} has none", item.id);
            }
        }
    }
}
