use std::fmt::Write;

use prompt_redaction::fields::UNNAMED;
use request_texts::Step;

use crate::names::Names;

const LONGEST_NAME_IN_A_PATH: usize = 128;

fn is_bare(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') && !name.starts_with(|first: char| first.is_ascii_digit())
}

pub fn path(names: &Names, steps: &[Step]) -> String {
    let mut path = "$".to_string();
    for step in steps {
        match step {
            Step::Item(index) => {
                let _ = write!(path, "[{index}]");
            }
            Step::Member(name) if name.len() > LONGEST_NAME_IN_A_PATH => path.push_str(".*"),
            Step::Member(name) => {
                let shown = engine::redact(name, names.hits(name));
                if is_bare(&shown) {
                    path.push('.');
                    path.push_str(&shown);
                } else {
                    path.push('[');
                    json::write_string(&mut path, &shown);
                    path.push(']');
                }
            }
        }
    }
    path
}

pub fn field(names: &Names, steps: &[Step]) -> String {
    let mut field = String::new();
    for step in steps {
        match step {
            Step::Item(_) => field.push_str("[]"),
            Step::Member(name) => {
                if !field.is_empty() {
                    field.push('.');
                }
                field.push_str(if names.is_shown(name) { name } else { UNNAMED });
            }
        }
    }
    if field.is_empty() { "document".to_string() } else { field }
}
