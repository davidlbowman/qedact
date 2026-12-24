use json::Value;

pub fn member<'settings>(table: Option<&'settings Value>, name: &str) -> Option<&'settings Value> {
    table.and_then(|table| table.get(name))
}

pub fn string_array(value: Option<&Value>, setting: &str) -> Result<Vec<String>, String> {
    let Some(value) = value else { return Ok(Vec::new()) };
    let not_strings = || format!("{setting} must be an array of strings");
    let items = value.as_array().ok_or_else(not_strings)?;
    items.iter().map(|item| item.as_str().map(str::to_string).ok_or_else(not_strings)).collect()
}

pub fn table_members<'settings>(value: Option<&'settings Value>, setting: &str) -> Result<&'settings [(String, Value)], String> {
    match value {
        None => Ok(&[]),
        Some(Value::Object(members)) => Ok(members.as_slice()),
        Some(_) => Err(format!("{setting} must be a table")),
    }
}

pub fn number(value: &Value, setting: &str) -> Result<f64, String> {
    value.as_f64().ok_or_else(|| format!("{setting} must be a number"))
}

pub fn whole_number(value: Option<&Value>, setting: &str, default: usize) -> Result<usize, String> {
    match value {
        Some(value) => value.as_u64().map(|number| number as usize).ok_or_else(|| format!("{setting} must be a whole number")),
        None => Ok(default),
    }
}

pub fn share(value: Option<&Value>, setting: &str, default: f64) -> Result<f64, String> {
    let Some(value) = value else { return Ok(default) };
    let share = number(value, setting)?;
    if (0.0..=1.0).contains(&share) {
        Ok(share)
    } else {
        Err(format!("{setting} must be between 0 and 1"))
    }
}

pub fn boolean(value: Option<&Value>, setting: &str, default: bool) -> Result<bool, String> {
    match value {
        None => Ok(default),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err(format!("{setting} must be true or false")),
    }
}

pub fn refuse_unknown_keys(value: Option<&Value>, setting: &str, allowed: &[&str]) -> Result<(), String> {
    for (key, _) in table_members(value, setting)? {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{setting}: unknown key {key}"));
        }
    }
    Ok(())
}
