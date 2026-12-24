use json::Value;

pub fn table_of_policy(policy_text: &str, name: &str) -> Result<Option<Value>, String> {
    let file = toml::parse(policy_text).map_err(|error| format!("line {}: {}", error.line, error.reason))?;
    Ok(file.get(name).cloned())
}
