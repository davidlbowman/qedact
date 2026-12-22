use json::Value;

pub fn member_mut<'a>(value: &'a mut Value, key: &str) -> Option<&'a mut Value> {
    match value {
        Value::Object(members) => members.iter_mut().find(|(name, _)| name == key).map(|(_, member)| member),
        _ => None,
    }
}

pub fn text_member_mut<'a>(value: &'a mut Value, key: &str) -> Option<&'a mut String> {
    match member_mut(value, key) {
        Some(Value::String(text)) => Some(text),
        _ => None,
    }
}

pub fn index_of(value: &Value) -> u64 {
    value.get("index").and_then(Value::as_u64).unwrap_or(0)
}

pub fn number(value: u64) -> Value {
    Value::Number(value.to_string())
}

pub fn object(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(key, member)| (key.to_string(), member)).collect())
}
