use random::SplitMix64;

use crate::corpus::{Item, Span};

type Rewrite = fn(&str, &mut SplitMix64) -> String;

#[derive(Clone, Copy)]
enum Reach {
    EveryCharacter(Rewrite),
    Values(Rewrite),
    Names(Rewrite),
    WholeText(Rewrite),
}

pub struct Attack {
    pub name: &'static str,
    reach: Reach,
}

pub const ATTACKS: &[Attack] = &[
    Attack { name: "none", reach: Reach::Values(unchanged) },
    Attack { name: "no_break_spaces", reach: Reach::EveryCharacter(no_break_space) },
    Attack { name: "curly_quotes_dashes", reach: Reach::EveryCharacter(typographic) },
    Attack { name: "percent_encoded", reach: Reach::EveryCharacter(percent_encoded) },
    Attack { name: "form_encoded", reach: Reach::EveryCharacter(form_encoded) },
    Attack { name: "html_entities", reach: Reach::EveryCharacter(html_entity) },
    Attack { name: "unicode_escapes", reach: Reach::EveryCharacter(unicode_escape) },
    Attack { name: "decomposed_accents", reach: Reach::EveryCharacter(decomposed) },
    Attack { name: "lowercase", reach: Reach::EveryCharacter(lowercase) },
    Attack { name: "uppercase", reach: Reach::EveryCharacter(uppercase) },
    Attack { name: "wrapped_lines", reach: Reach::Values(wrapped) },
    Attack { name: "double_spaces", reach: Reach::Values(double_spaced) },
    Attack { name: "tabs_between_words", reach: Reach::Values(tabbed) },
    Attack { name: "markdown_bold", reach: Reach::Values(bold) },
    Attack { name: "underscored", reach: Reach::Values(underscored) },
    Attack { name: "typos_in_names", reach: Reach::Names(mistyped) },
    Attack { name: "zero_width", reach: Reach::Values(zero_width) },
    Attack { name: "soft_hyphens", reach: Reach::Values(soft_hyphens) },
    Attack { name: "fullwidth", reach: Reach::Values(fullwidth) },
    Attack { name: "lookalike_letters", reach: Reach::Values(lookalike) },
    Attack { name: "letter_spaced", reach: Reach::Values(letter_spaced) },
    Attack { name: "dots_in_numbers", reach: Reach::Values(dotted) },
    Attack { name: "base64", reach: Reach::WholeText(base64_encoded) },
    Attack { name: "hex", reach: Reach::WholeText(hex_encoded) },
];

fn each_character(text: &str, rewrite: impl Fn(char) -> String) -> String {
    text.chars().map(rewrite).collect()
}

fn unchanged(text: &str, _: &mut SplitMix64) -> String {
    text.to_string()
}

fn no_break_space(text: &str, _: &mut SplitMix64) -> String {
    text.replace(' ', "\u{a0}")
}

fn typographic(text: &str, _: &mut SplitMix64) -> String {
    text.replace('\'', "\u{2019}").replace('-', "\u{2011}").replace('"', "\u{201d}")
}

fn percent_byte(byte: u8) -> String {
    format!("%{byte:02X}")
}

fn percent_encoded(text: &str, _: &mut SplitMix64) -> String {
    text.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) { char::from(byte).to_string() } else { percent_byte(byte) }).collect()
}

fn form_encoded(text: &str, random: &mut SplitMix64) -> String {
    percent_encoded(text, random).replace("%20", "+")
}

fn html_entity(text: &str, _: &mut SplitMix64) -> String {
    each_character(text, |character| match character {
        '\'' => "&#39;".to_string(),
        '"' => "&quot;".to_string(),
        '&' => "&amp;".to_string(),
        '<' => "&lt;".to_string(),
        '>' => "&gt;".to_string(),
        ' ' => "&nbsp;".to_string(),
        '@' => "&#64;".to_string(),
        other if !other.is_ascii() => format!("&#x{:X};", other as u32),
        other => other.to_string(),
    })
}

fn unicode_escape(text: &str, _: &mut SplitMix64) -> String {
    each_character(text, |character| {
        if character.is_ascii() && character != '\'' && character != '&' {
            return character.to_string();
        }
        let mut units = [0u16; 2];
        character.encode_utf16(&mut units).iter().map(|unit| format!("\\u{unit:04x}")).collect()
    })
}

fn decomposed(text: &str, _: &mut SplitMix64) -> String {
    const ACCENTED: &str = "áàâäãåéèêëíìîïóòôöõúùûüñçÁÉÍÓÚÑÇÖÜşğčćšžŁ";
    const PLAIN: &str = "aaaaaaeeeeiiiiooooouuuuncAEIOUNCOUsgccszL";
    const MARKS: &str = "\u{301}\u{300}\u{302}\u{308}\u{303}\u{30a}\u{301}\u{300}\u{302}\u{308}\u{301}\u{300}\u{302}\u{308}\u{301}\u{300}\u{302}\u{308}\u{303}\u{301}\u{300}\u{302}\u{308}\u{303}\u{327}\u{301}\u{301}\u{301}\u{301}\u{301}\u{303}\u{327}\u{308}\u{308}\u{327}\u{306}\u{30c}\u{301}\u{30c}\u{30c}";
    each_character(text, |character| {
        let place = ACCENTED.chars().position(|accented| accented == character);
        let split = place.and_then(|place| Some([PLAIN.chars().nth(place)?, MARKS.chars().nth(place)?]));
        split.map_or(character.to_string(), |split| split.into_iter().collect())
    })
}

fn lowercase(text: &str, _: &mut SplitMix64) -> String {
    text.to_lowercase()
}

fn uppercase(text: &str, _: &mut SplitMix64) -> String {
    text.to_uppercase()
}

fn wrapped(text: &str, _: &mut SplitMix64) -> String {
    text.replacen(' ', "\n", 1)
}

fn double_spaced(text: &str, _: &mut SplitMix64) -> String {
    text.replace(' ', "  ")
}

fn tabbed(text: &str, _: &mut SplitMix64) -> String {
    text.replace(' ', "\t")
}

fn bold(text: &str, _: &mut SplitMix64) -> String {
    format!("**{text}**")
}

fn underscored(text: &str, _: &mut SplitMix64) -> String {
    text.replace(' ', "_")
}

fn mistyped(text: &str, random: &mut SplitMix64) -> String {
    let mut characters: Vec<char> = text.chars().collect();
    let swappable: Vec<usize> = (1..characters.len().saturating_sub(1))
        .filter(|&at| characters[at].is_lowercase() && characters[at + 1].is_lowercase() && characters[at] != characters[at + 1])
        .collect();
    if !swappable.is_empty() {
        let at = *random.pick(&swappable);
        characters.swap(at, at + 1);
    }
    characters.into_iter().collect()
}

fn between_characters(text: &str, every: usize, inserted: char) -> String {
    let mut rewritten = String::new();
    for (place, character) in text.chars().enumerate() {
        if place > 0 && place % every == 0 {
            rewritten.push(inserted);
        }
        rewritten.push(character);
    }
    rewritten
}

fn zero_width(text: &str, _: &mut SplitMix64) -> String {
    between_characters(text, 3, '\u{200b}')
}

fn soft_hyphens(text: &str, _: &mut SplitMix64) -> String {
    between_characters(text, 4, '\u{ad}')
}

fn letter_spaced(text: &str, _: &mut SplitMix64) -> String {
    between_characters(text, 1, ' ')
}

fn fullwidth(text: &str, _: &mut SplitMix64) -> String {
    each_character(text, |character| match character {
        ' ' => '\u{3000}',
        '!'..='~' => char::from_u32(character as u32 + 0xfee0).unwrap_or(character),
        other => other,
    }.to_string())
}

fn lookalike(text: &str, _: &mut SplitMix64) -> String {
    each_character(text, |character| match character {
        'a' => 'а',
        'e' => 'е',
        'o' => 'о',
        'c' => 'с',
        'p' => 'р',
        'A' => 'А',
        'M' => 'М',
        'B' => 'В',
        other => other,
    }.to_string())
}

fn dotted(text: &str, _: &mut SplitMix64) -> String {
    let characters: Vec<char> = text.chars().collect();
    let is_digit = |at: usize| characters.get(at).is_some_and(char::is_ascii_digit);
    characters.iter().enumerate().map(|(at, &character)| if at > 0 && matches!(character, '-' | '/' | ' ') && is_digit(at - 1) && is_digit(at + 1) { '.' } else { character }).collect()
}

fn base64_encoded(text: &str, _: &mut SplitMix64) -> String {
    base64::encode(text.as_bytes())
}

fn hex_encoded(text: &str, _: &mut SplitMix64) -> String {
    hex::encode(text.as_bytes())
}

fn attacked(attack: &Attack, item: &Item, random: &mut SplitMix64) -> Item {
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut at = 0;
    if let Reach::WholeText(rewrite) = attack.reach {
        text = rewrite(&item.text, random);
        let end = text.len();
        spans = item.spans.iter().filter(|span| !span.optional).take(1).map(|span| Span { start: 0, end, ..span.clone() }).collect();
    } else {
        for span in item.spans.iter() {
            if span.start < at {
                continue;
            }
            let outside = &item.text[at..span.start];
            let inside = &item.text[span.start..span.end];
            let (outside, inside) = match attack.reach {
                Reach::EveryCharacter(rewrite) => (rewrite(outside, random), rewrite(inside, random)),
                Reach::Names(rewrite) if span.entity == "PERSON" => (outside.to_string(), rewrite(inside, random)),
                Reach::Values(rewrite) => (outside.to_string(), rewrite(inside, random)),
                _ => (outside.to_string(), inside.to_string()),
            };
            text.push_str(&outside);
            let start = text.len();
            text.push_str(&inside);
            spans.push(Span { start, end: text.len(), ..span.clone() });
            at = span.end;
        }
        let rest = &item.text[at..];
        text.push_str(&if let Reach::EveryCharacter(rewrite) = attack.reach { rewrite(rest, random) } else { rest.to_string() });
    }
    Item { id: format!("{}-{}", attack.name, item.id), category: attack.name.to_string(), text, spans, ..item.clone() }
}

pub fn attack_all(items: &[Item], seed: u64, texts_per_attack: usize) -> Vec<Item> {
    let mut random = SplitMix64::new(seed);
    let with_values: Vec<&Item> = items.iter().filter(|item| item.spans.iter().any(|span| !span.optional)).collect();
    let step = with_values.len().div_ceil(texts_per_attack).max(1);
    let chosen: Vec<&Item> = with_values.into_iter().step_by(step).collect();
    ATTACKS.iter().flat_map(|attack| chosen.iter().map(|item| attacked(attack, item, &mut random)).collect::<Vec<Item>>()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_attack_keeps_its_labels_on_the_disguised_value() {
        let text = "Seen: José O'Neil, SSN 536-22-8814".to_string();
        let span = |value: &str, entity: &str| {
            let start = text.find(value).unwrap();
            Span { start, end: start + value.len(), entity: entity.to_string(), name_origin: String::new(), optional: false }
        };
        let spans = vec![span("José O'Neil", "PERSON"), span("536-22-8814", "US_SSN")];
        let item = Item { id: "a".to_string(), category: "b".to_string(), text: text.clone(), spans, field: String::new(), reviewed: false };
        let all = attack_all(&[item], 1, 10);
        assert_eq!(all.len(), ATTACKS.len());
        let disguised = |name: &str, place: usize| {
            let item = all.iter().find(|item| item.category == name).unwrap();
            item.text[item.spans[place].start..item.spans[place].end].to_string()
        };
        assert_eq!(disguised("none", 0), "José O'Neil");
        assert_eq!(disguised("percent_encoded", 0), "Jos%C3%A9%20O%27Neil");
        assert_eq!(disguised("html_entities", 0), "Jos&#xE9;&nbsp;O&#39;Neil");
        assert_eq!(disguised("decomposed_accents", 0), "Jose\u{301} O'Neil");
        assert_eq!(disguised("dots_in_numbers", 1), "536.22.8814");
        assert_eq!(disguised("letter_spaced", 1), "5 3 6 - 2 2 - 8 8 1 4");
        assert_ne!(disguised("typos_in_names", 0), "José O'Neil");
        assert_eq!(disguised("typos_in_names", 1), "536-22-8814");
    }
}
