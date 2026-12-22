use std::io::{BufRead, Write};

use cli::{fail, read_file, workspace_path, Flags};
use evaluation::corpus::{parse_items, to_json, Item, Span};

use crate::private_file;

const COMMANDS: &str = "enter accepts · r N rejects label N · t N ENTITY retypes it · + ENTITY text adds one · s skips · d drops the text · q quits";

#[derive(Debug, PartialEq)]
enum Decision {
    Accept,
    Skip,
    Drop,
    Quit,
    Edited,
    Unclear(String),
}

pub fn run(mut flags: Flags) {
    let path = workspace_path(&flags.positional());
    let mut reviews_everything = false;
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--all" => reviews_everything = true,
            _ => flags.unknown(&flag),
        }
    }
    let mut items = parse_items(&read_file(&path)).unwrap_or_else(|error| fail(&format!("{path} {error}")));
    let mut position = 0;
    let stdin = std::io::stdin();
    let mut commands = stdin.lock().lines();
    while position < items.len() {
        if items[position].reviewed && !reviews_everything {
            position += 1;
            continue;
        }
        show(&items[position], items.iter().filter(|item| !item.reviewed).count());
        print!("> ");
        let _ = std::io::stdout().flush();
        let command = match commands.next() {
            Some(Ok(command)) => command,
            _ => break,
        };
        match decide(&command, &mut items[position]) {
            Decision::Accept => {
                items[position].reviewed = true;
                save(&path, &items);
                position += 1;
            }
            Decision::Drop => {
                items.remove(position);
                save(&path, &items);
            }
            Decision::Skip => position += 1,
            Decision::Quit => break,
            Decision::Edited => {}
            Decision::Unclear(reason) => println!("{reason}\n{COMMANDS}"),
        }
    }
    let unreviewed = items.iter().filter(|item| !item.reviewed).count();
    println!("{} texts, {unreviewed} still unreviewed; eval scores only the reviewed ones", items.len());
}

fn save(path: &str, items: &[Item]) {
    let lines: String = items.iter().map(|item| to_json(item) + "\n").collect();
    private_file::replace(path, lines.as_bytes()).unwrap_or_else(|error| fail(&error));
}

fn one_line(piece: &str) -> String {
    piece.replace('\n', "⏎").replace('\t', " ")
}

fn marked(text: &str, spans: &[Span]) -> String {
    let mut shown = String::new();
    let mut copied_to = 0;
    for (index, span) in spans.iter().enumerate() {
        if span.start < copied_to {
            continue;
        }
        shown.push_str(&one_line(&text[copied_to..span.start]));
        shown.push_str(&format!("⟦{}⟧{}", one_line(&text[span.start..span.end]), index + 1));
        copied_to = span.end;
    }
    shown.push_str(&one_line(&text[copied_to..]));
    shown
}

fn show(item: &Item, unreviewed: usize) {
    let state = if item.reviewed { "reviewed" } else { "unreviewed" };
    println!("\n[{}] {} · {}   ({state}; {unreviewed} unreviewed in all)", item.id, item.category, item.field);
    println!("{}", marked(&item.text, &item.spans));
    for (index, span) in item.spans.iter().enumerate() {
        println!("  {} {}  {}", index + 1, span.entity, one_line(&item.text[span.start..span.end]));
    }
}

fn is_entity_name(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|character| character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_')
}

fn label_number(word: Option<&str>, item: &Item) -> Result<usize, String> {
    let number: usize = word.and_then(|word| word.parse().ok()).ok_or("which label? give its number")?;
    if number == 0 || number > item.spans.len() {
        return Err(format!("there is no label {number}"));
    }
    Ok(number - 1)
}

fn add_label(item: &mut Item, entity: &str, wanted: &str) -> Result<(), String> {
    let overlaps_a_label = |start: usize, end: usize| item.spans.iter().any(|span| start < span.end && span.start < end);
    let start = item
        .text
        .match_indices(wanted)
        .map(|(start, _)| start)
        .find(|&start| !overlaps_a_label(start, start + wanted.len()))
        .ok_or_else(|| format!("\"{wanted}\" isn't in the text outside the labels it has"))?;
    item.spans.push(Span { start, end: start + wanted.len(), entity: entity.to_string(), name_origin: String::new(), optional: false });
    item.spans.sort_by_key(|span| span.start);
    Ok(())
}

fn decide(command: &str, item: &mut Item) -> Decision {
    let command = command.trim();
    let mut words = command.split_whitespace();
    let edited = match words.next() {
        None | Some("a") => return Decision::Accept,
        Some("s") => return Decision::Skip,
        Some("d") => return Decision::Drop,
        Some("q") => return Decision::Quit,
        Some("r") => label_number(words.next(), item).map(|index| {
            item.spans.remove(index);
        }),
        Some("t") => label_number(words.next(), item).and_then(|index| match words.next() {
            Some(entity) if is_entity_name(entity) => {
                item.spans[index].entity = entity.to_string();
                Ok(())
            }
            _ => Err("retype to what? give an entity such as PERSON".to_string()),
        }),
        Some("+") => match words.next() {
            Some(entity) if is_entity_name(entity) => {
                let wanted = command[1..].trim_start()[entity.len()..].trim();
                if wanted.is_empty() {
                    Err("add which text?".to_string())
                } else {
                    add_label(item, entity, wanted)
                }
            }
            _ => Err("add as what? give an entity such as PERSON, then the text".to_string()),
        },
        Some(other) => Err(format!("unknown command {other}")),
    };
    match edited {
        Ok(()) => Decision::Edited,
        Err(reason) => Decision::Unclear(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item() -> Item {
        let text = "paged Dr Ada Okafor about MRN 48213977, Ada again";
        let span = |start: usize, end: usize, entity: &str| Span { start, end, entity: entity.to_string(), name_origin: String::new(), optional: false };
        Item {
            id: "labs-00000".to_string(),
            category: "labs".to_string(),
            text: text.to_string(),
            spans: vec![span(9, 19, "PERSON"), span(30, 38, "PHONE_NUMBER")],
            field: "log.body".to_string(),
            reviewed: false,
        }
    }

    #[test]
    fn marks_each_label_with_its_number() {
        assert_eq!(marked(&item().text, &item().spans), "paged Dr ⟦Ada Okafor⟧1 about MRN ⟦48213977⟧2, Ada again");
    }

    #[test]
    fn retypes_rejects_and_adds_labels() {
        let mut reviewed = item();
        assert_eq!(decide("t 2 MEDICAL_RECORD_NUMBER", &mut reviewed), Decision::Edited);
        assert_eq!(reviewed.spans[1].entity, "MEDICAL_RECORD_NUMBER");
        assert_eq!(decide("+ PERSON Ada", &mut reviewed), Decision::Edited);
        assert_eq!(&reviewed.text[reviewed.spans[2].start..reviewed.spans[2].end], "Ada");
        assert_eq!(reviewed.spans[2].start, 40);
        assert_eq!(decide("r 1", &mut reviewed), Decision::Edited);
        assert_eq!(reviewed.spans.len(), 2);
        assert_eq!(decide("", &mut reviewed), Decision::Accept);
    }

    #[test]
    fn explains_what_it_cannot_do() {
        let mut reviewed = item();
        assert!(matches!(decide("r 9", &mut reviewed), Decision::Unclear(_)));
        assert!(matches!(decide("t 1 person", &mut reviewed), Decision::Unclear(_)));
        assert!(matches!(decide("+ PERSON Zed", &mut reviewed), Decision::Unclear(_)));
        assert!(matches!(decide("x", &mut reviewed), Decision::Unclear(_)));
        assert_eq!(reviewed, item());
    }
}
