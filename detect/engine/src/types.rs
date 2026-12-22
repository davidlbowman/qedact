use json::Value;
use patterns::{Recognizers, TypeDefinition, TypePattern};

use crate::settings_values::{boolean, refuse_unknown_keys, share, string_array};
use crate::unverified::UNVERIFIED_ENTITY;

const SETTINGS: &[&str] = &[
    "name", "enabled", "patterns", "words", "words_file", "case_sensitive", "checksum", "context", "score", "keys", "replace_built_in", "must_match", "must_not_match",
];
pub const SENSITIVE_KEY_ENTITY: &str = "SENSITIVE_KEY";
const LONGEST_NAME: usize = 64;

pub struct DefinedType {
    pub definition: TypeDefinition,
    pub enabled: bool,
    pub keys: Vec<String>,
    pub must_match: Vec<String>,
    pub must_not_match: Vec<String>,
}

impl DefinedType {
    fn finds_something_new(&self) -> bool {
        !(self.definition.patterns.is_empty() && self.definition.words.is_empty() && self.keys.is_empty())
    }
}

fn is_valid_name(name: &str) -> bool {
    let is_allowed = |character: char| character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_';
    name.len() <= LONGEST_NAME && name.starts_with(|first: char| first.is_ascii_uppercase()) && name.chars().all(is_allowed)
}

fn optional_text(value: Option<&Value>, setting: &str) -> Result<Option<String>, String> {
    match value {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("{setting} must be a string")),
    }
}

fn optional_score(value: Option<&Value>, setting: &str) -> Result<Option<f64>, String> {
    value.map(|score| share(Some(score), setting, 0.0)).transpose()
}

fn parse_pattern(pattern: &Value) -> Result<TypePattern, String> {
    if let Some(regex) = pattern.as_str() {
        return Ok(TypePattern { regex: regex.to_string(), score: None });
    }
    refuse_unknown_keys(Some(pattern), "patterns", &["regex", "score"])?;
    let regex = optional_text(pattern.get("regex"), "a pattern's regex")?.ok_or("a pattern table needs a regex")?;
    Ok(TypePattern { regex, score: optional_score(pattern.get("score"), "a pattern's score")? })
}

fn parse_patterns(patterns: Option<&Value>) -> Result<Vec<TypePattern>, String> {
    let Some(patterns) = patterns else { return Ok(Vec::new()) };
    patterns.as_array().ok_or("patterns must be an array")?.iter().map(parse_pattern).collect()
}

fn words_of_file(contents: &str) -> impl Iterator<Item = String> + '_ {
    contents.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).map(str::to_string)
}

fn parse_type(table: &Value, name: &str, read_file: &dyn Fn(&str) -> Result<String, String>) -> Result<DefinedType, String> {
    refuse_unknown_keys(Some(table), "the entry", SETTINGS)?;
    if !is_valid_name(name) {
        return Err(format!("a name is capital letters, digits and underscores, at most {LONGEST_NAME}, and starts with a letter"));
    }
    if [SENSITIVE_KEY_ENTITY, UNVERIFIED_ENTITY].contains(&name) {
        return Err("the name is one qedact uses itself".to_string());
    }
    let strings = |setting: &str| string_array(table.get(setting), setting);
    let mut words = strings("words")?;
    if let Some(path) = optional_text(table.get("words_file"), "words_file")? {
        words.extend(words_of_file(&read_file(&path)?));
    }
    let patterns = parse_patterns(table.get("patterns"))?;
    let checksum = optional_text(table.get("checksum"), "checksum")?;
    if checksum.is_some() && patterns.is_empty() {
        return Err("a checksum checks what the entry's own patterns match, and it has none".to_string());
    }
    let context_words = strings("context")?;
    if let Some(phrase) = context_words.iter().find(|word| word.is_empty() || word.contains(char::is_whitespace)) {
        return Err(format!("context {phrase:?} must be a single word"));
    }
    Ok(DefinedType {
        definition: TypeDefinition {
            entity: name.to_string(),
            replaces_built_in: boolean(table.get("replace_built_in"), "replace_built_in", false)?,
            patterns,
            words,
            case_sensitive: boolean(table.get("case_sensitive"), "case_sensitive", false)?,
            checksum,
            context_words,
            score: optional_score(table.get("score"), "score")?,
        },
        enabled: boolean(table.get("enabled"), "enabled", true)?,
        keys: strings("keys")?,
        must_match: strings("must_match")?,
        must_not_match: strings("must_not_match")?,
    })
}

fn type_tables(types: Option<&Value>) -> Result<&[Value], String> {
    let Some(types) = types else { return Ok(&[]) };
    types.as_array().map(Vec::as_slice).ok_or_else(|| "[[detect.types]] must be an array of tables".to_string())
}

pub fn parse_types(types: Option<&Value>, read_file: &dyn Fn(&str) -> Result<String, String>) -> Result<Vec<DefinedType>, String> {
    let mut defined: Vec<DefinedType> = Vec::new();
    for (index, table) in type_tables(types)?.iter().enumerate() {
        let name = table.get("name").and_then(Value::as_str).ok_or_else(|| format!("[[detect.types]] entry {} needs a name", index + 1))?;
        if defined.iter().any(|earlier| earlier.definition.entity == name) {
            return Err(format!("detect.types {name}: the name has two entries; put them in one"));
        }
        defined.push(parse_type(table, name, read_file).map_err(|error| format!("detect.types {name}: {error}"))?);
    }
    Ok(defined)
}

pub fn recognizers_with(defined: &[DefinedType], model_entities: &[&str], is_ignored: &dyn Fn(&str) -> bool) -> Result<Recognizers, String> {
    let mut recognizers = Recognizers::new();
    let built_in: Vec<String> = recognizers.entities().iter().map(|entity| entity.to_string()).collect();
    for defined_type in defined {
        let name = &defined_type.definition.entity;
        let is_built_in = built_in.contains(name);
        if !is_built_in && !defined_type.finds_something_new() && !model_entities.contains(&name.as_str()) {
            return Err(format!("detect.types {name}: it isn't a built-in type, and the entry has no patterns, words or keys"));
        }
        if !is_built_in && defined_type.definition.replaces_built_in {
            return Err(format!("detect.types {name}: replace_built_in is set, but it isn't a built-in type"));
        }
        recognizers.define(&defined_type.definition).map_err(|error| format!("detect.types {name}: {error}"))?;
        if is_ignored(name) {
            recognizers.remove(name);
        }
    }
    Ok(recognizers)
}

pub fn word_files(policy_text: &str) -> Vec<String> {
    let Ok(policy) = toml::parse(policy_text) else { return Vec::new() };
    let types = policy.get("detect").and_then(|detect| detect.get("types"));
    type_tables(types).unwrap_or_default().iter().filter_map(|table| table.get("words_file").and_then(Value::as_str)).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::word_files;
    use crate::{Detector, Policy};

    const BADGES: &str = r#"
[[detect.types]]
name = "BADGE"
patterns = ['\bB-\d{4}\b', { regex = '\b\d{4}\b', score = 0.1 }]
words = ["front desk"]
context = ["badge"]
keys = ["badge_(id|no)"]
must_match = ["B-1234", "her badge is 7731", "badge_no=x9"]
must_not_match = ["port 7731"]
"#;

    fn found(policy: &Policy, text: &str) -> Vec<(String, String)> {
        let hits = Detector::patterns_only(0).analyze(&[text.to_string()], policy).0.remove(0);
        hits.into_iter().map(|hit| (hit.entity, text[hit.start..hit.end].to_string())).collect()
    }

    fn refusal(policy: &str) -> String {
        Policy::parse(policy).err().unwrap_or_default()
    }

    fn entry(settings: &str) -> String {
        format!("[[detect.types]]\nname = 'BADGE'\n{settings}\n")
    }

    #[test]
    fn a_defined_type_is_found_in_text_and_names_the_values_of_its_keys() {
        let policy = Policy::parse(BADGES).unwrap();
        let badge = |value: &str| ("BADGE".to_string(), value.to_string());
        assert_eq!(found(&policy, "B-1234 left the front desk"), vec![badge("B-1234"), badge("front desk")]);
        assert_eq!(found(&policy, r#"{"badgeId": "anything at all"}"#), vec![badge("anything at all")]);
        assert!(policy.redacts_key("employee.badge_id") && policy.redacts_key("badgeNo") && !policy.redacts_key("badge"));
        assert_eq!(policy.entity_of_whole_value("employee.badge_id"), Some("BADGE"));
    }

    #[test]
    fn a_defined_type_is_not_taken_for_an_event_time() {
        let policy = Policy::parse(&entry(r"patterns = ['\b1\d{9}\b']")).unwrap();
        assert_eq!(found(&policy, "account 1712345678"), vec![("BADGE".to_string(), "1712345678".to_string())]);
    }

    #[test]
    fn a_type_can_be_turned_off_and_ignored_types_need_no_examples() {
        let off = Policy::parse("[[detect.types]]\nname = 'EMAIL_ADDRESS'\nenabled = false").unwrap();
        assert!(found(&off, "mail ada@example.org").iter().all(|(entity, _)| entity != "EMAIL_ADDRESS"));
        assert!(off.ignores("EMAIL_ADDRESS"));
        let draft = Policy::parse(&format!("{BADGES}enabled = false")).unwrap();
        assert!(found(&draft, "B-1234").is_empty() && !draft.redacts_key("badge_id"));
    }

    #[test]
    fn refusals_name_the_entry_and_what_is_wrong() {
        for (settings, reason) in [
            ("patterns = ['(']", "pattern \"(\""),
            ("colour = 1", "unknown key colour"),
            ("", "no patterns, words or keys"),
            ("replace_built_in = true\nwords = ['x']", "isn't a built-in type"),
            ("words = ['x']\nchecksum = 'luhn'", "has none"),
            ("patterns = ['x']\nchecksum = 'crc'", "isn't one of"),
            ("patterns = ['x']\nscore = 3", "between 0 and 1"),
            ("words = ['x']\ncontext = ['two words']", "single word"),
            ("words = ['x']\nmust_match = ['y']", "must_match \"y\" isn't found"),
            ("words = ['x']\nmust_not_match = ['an x']", "must_not_match \"an x\" is found"),
            ("words = ['x']\nkeys = ['(']", "keys"),
            ("words_file = 'words.txt'", "words.txt"),
        ] {
            let refused = refusal(&entry(settings));
            assert!(refused.contains("BADGE") && refused.contains(reason), "{settings}: {refused}");
        }
        assert!(refusal("[[detect.types]]\nwords = ['x']").contains("entry 1 needs a name"));
        assert!(refusal("[[detect.types]]\nname = 'badge'\nwords = ['x']").contains("capital letters"));
        assert!(refusal("[[detect.types]]\nname = 'SENSITIVE_KEY'\nwords = ['x']").contains("itself"));
        assert!(refusal(&entry("words = ['x']").repeat(2)).contains("two entries"));
    }

    #[test]
    fn a_word_file_holds_one_word_or_phrase_a_line() {
        let text = entry("words_file = 'sites.txt'");
        assert_eq!(word_files(&text), vec!["sites.txt"]);
        let policy = Policy::parse_with_files(&text, &|path| Ok(format!("# {path}\nHarbor House\n\n  Elm Annex  \n"))).unwrap();
        assert_eq!(found(&policy, "from elm annex to Harbor House").len(), 2);
    }
}
