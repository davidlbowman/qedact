use json::Value;

pub fn table_of_policy(policy_text: &str, name: &str) -> Result<Option<Value>, String> {
    let file = toml::parse(policy_text).map_err(|error| format!("line {}: {}", error.line, error.reason))?;
    Ok(file.get(name).cloned())
}

pub fn string_list(value: Option<&Value>, setting: &str) -> Result<Vec<String>, String> {
    let Some(value) = value else { return Ok(Vec::new()) };
    let not_strings = || format!("{setting} must be an array of strings");
    value.as_array().ok_or_else(not_strings)?.iter().map(|item| item.as_str().map(str::to_string).ok_or_else(not_strings)).collect()
}

pub fn refuse_unknown_keys(value: &Value, setting: &str, allowed: &[&str]) -> Result<(), String> {
    let Value::Object(members) = value else {
        return Err(format!("{setting} must be a table"));
    };
    match members.iter().find(|(key, _)| !allowed.contains(&key.as_str())) {
        Some((key, _)) => Err(format!("{setting}: unknown key {key}")),
        None => Ok(()),
    }
}
