use std::collections::HashMap;

use engine::Policy;
use json::Value;
use prompt_redaction::json_shape::looks_like_json;
use prompt_redaction::scan::ScannedText;
use request_texts::Leaf;

use crate::names::Names;
use crate::Unreadable;

const MOST_PATH_BYTES: usize = 256 << 20;
const BYTES_OF_A_STEP: usize = 32;
const FEWEST_IDENTIFIER_DIGITS: usize = 5;
const LONGEST_KEY_READ_WITH_ITS_VALUE: usize = 64;
const NAME_FIELD: &str = "json.names";

pub struct Slot {
    pub was_number: bool,
    pub name: Option<String>,
    pub sensitive_name: Option<String>,
}

#[derive(Clone, Copy)]
struct Above<'document> {
    name: Option<&'document str>,
    is_keyed: bool,
    sensitive_name: Option<&'document str>,
    path_bytes: usize,
}

struct Reader<'scan> {
    policy: &'scan Policy,
    names: &'scan mut Names,
    slots: Vec<Slot>,
    path_bytes: usize,
}

fn is_long_enough_to_identify(digits: &str) -> bool {
    digits.bytes().filter(u8::is_ascii_digit).count() >= FEWEST_IDENTIFIER_DIGITS
}

impl Reader<'_> {
    fn add_slot(&mut self, above: Above, was_number: bool) {
        self.path_bytes = self.path_bytes.saturating_add(above.path_bytes);
        self.slots.push(Slot { was_number, name: above.name.map(str::to_string), sensitive_name: above.sensitive_name.map(str::to_string) });
    }

    fn quoted(&mut self, value: &Value, above: Above) -> Result<Value, Unreadable> {
        if self.path_bytes > MOST_PATH_BYTES {
            return Err(Unreadable::PathsTooLong);
        }
        let below = Above { path_bytes: above.path_bytes + BYTES_OF_A_STEP, ..above };
        Ok(match value {
            Value::String(text) => {
                self.add_slot(above, false);
                Value::String(text.clone())
            }
            Value::Number(digits) if above.sensitive_name.is_some() || (above.is_keyed && is_long_enough_to_identify(digits)) => {
                self.add_slot(above, true);
                Value::String(digits.clone())
            }
            Value::Array(items) => {
                let mut quoted = Vec::with_capacity(items.len());
                for item in items {
                    quoted.push(self.quoted(item, below)?);
                }
                Value::Array(quoted)
            }
            Value::Object(members) => {
                let mut quoted = Vec::with_capacity(members.len());
                for (name, member) in members {
                    let (is_sensitive, is_keyed) = self.names.learn(self.policy, name);
                    let sensitive_name = if is_sensitive { Some(name.as_str()) } else { above.sensitive_name };
                    let above = Above { name: Some(name), is_keyed, sensitive_name, path_bytes: below.path_bytes + name.len() };
                    quoted.push((name.clone(), self.quoted(member, above)?));
                }
                Value::Object(quoted)
            }
            other => other.clone(),
        })
    }
}

pub fn read(policy: &Policy, names: &mut Names, document: &Value) -> Result<(Value, Vec<Leaf>, Vec<Slot>), Unreadable> {
    let mut reader = Reader { policy, names, slots: Vec::new(), path_bytes: 0 };
    let quoted = reader.quoted(document, Above { name: None, is_keyed: false, sensitive_name: None, path_bytes: 0 })?;
    let slots = reader.slots;
    let leaves = request_texts::leaves_of(&quoted);
    if leaves.len() != slots.len() {
        return Err(Unreadable::TextsMiscounted);
    }
    Ok((quoted, leaves, slots))
}

#[derive(Default)]
pub struct Texts {
    pub texts: Vec<String>,
    pub fields: Vec<String>,
    prefixes: Vec<usize>,
    seen: HashMap<String, HashMap<String, usize>>,
}

fn is_readable_key(name: &str) -> bool {
    name.len() <= LONGEST_KEY_READ_WITH_ITS_VALUE && !name.is_empty() && !name.contains([':', '"', '\'', '=']) && !name.contains(char::is_control)
}

impl Texts {
    pub fn count(&self) -> usize {
        self.texts.len()
    }

    fn push(&mut self, field: String, prefix: usize, text: String) -> usize {
        self.fields.push(field);
        self.prefixes.push(prefix);
        self.texts.push(text);
        self.texts.len() - 1
    }

    pub fn add(&mut self, slot: &Slot, text: &str) -> usize {
        let name = slot.name.as_deref().unwrap_or("");
        if let Some(&number) = self.seen.get(name).and_then(|numbers| numbers.get(text)) {
            return number;
        }
        let field = format!("json[{name}]");
        let number = if is_readable_key(name) && !looks_like_json(text) {
            self.push(field, name.len() + 2, format!("{name}: {text}"))
        } else {
            self.push(field, 0, text.to_string())
        };
        self.seen.entry(name.to_string()).or_default().insert(text.to_string(), number);
        number
    }

    pub fn add_name(&mut self, name: &str) {
        self.push(NAME_FIELD.to_string(), 0, name.to_string());
    }

    pub fn within_value(&self, number: usize, scanned: &ScannedText) -> ScannedText {
        let prefix = self.prefixes[number];
        let mut within = scanned.clone();
        if prefix > 0 {
            within.hits.retain(|hit| hit.end > prefix);
            for hit in within.hits.iter_mut() {
                hit.start = hit.start.saturating_sub(prefix);
                hit.end -= prefix;
            }
        }
        within
    }
}
