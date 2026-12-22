use json::Value;
use request_texts::{Leaf, Step};

pub const EXEMPT_PATHS: [&str; 45] = [
    ".model",
    ".models[]",
    ".route",
    ".service_tier",
    ".verbosity",
    ".reasoning_effort",
    ".reasoning.effort",
    ".reasoning.summary",
    ".modalities[]",
    ".image_config.aspect_ratio",
    ".image_config.image_size",
    ".prompt_cache_options.mode",
    ".prompt_cache_options.ttl",
    ".provider.data_collection",
    ".provider.sort",
    ".provider.sort.by",
    ".provider.order[]",
    ".provider.only[]",
    ".provider.ignore[]",
    ".provider.quantizations[]",
    ".provider.max_price.prompt",
    ".provider.max_price.completion",
    ".provider.max_price.request",
    ".provider.max_price.image",
    ".provider.max_price.audio",
    ".plugins[].id",
    ".plugins[].engine",
    ".plugins[].model",
    ".response_format.type",
    ".tool_choice.type",
    ".tools[].type",
    ".tools[].cache_control.type",
    ".tools[].cache_control.ttl",
    ".messages[].role",
    ".messages[].model",
    ".messages[].tool_calls[].type",
    ".messages[].content[].type",
    ".messages[].content[].cache_control.type",
    ".messages[].content[].cache_control.ttl",
    ".messages[].content[].input_audio.format",
    ".messages[].reasoning_details[].type",
    ".messages[].reasoning_details[].format",
    ".messages[].reasoning_details[].data",
    ".messages[].reasoning_details[].signature",
    ".prediction.type",
];

const ATTACHMENT_PATHS: [&str; 10] = [
    ".messages[].content[].image_url",
    ".messages[].content[].image_url.url",
    ".messages[].content[].input_audio.data",
    ".messages[].content[].video_url",
    ".messages[].content[].video_url.url",
    ".messages[].content[].file.file_data",
    ".messages[].content[].file.file_id",
    ".messages[].images[].image_url.url",
    ".messages[].audio.data",
    ".messages[].audio.id",
];

const HARMLESS_WORDS: [&str; 18] = [
    "", "string", "number", "integer", "boolean", "object", "array", "null", "function", "auto", "none", "required", "text", "low", "medium", "high", "minimal", "ephemeral",
];

const IDENTIFIER_PATHS: [&str; 15] = [
    ".user",
    ".session_id",
    ".prompt_cache_key",
    ".trace.trace_id",
    ".trace.parent_span_id",
    ".messages[].name",
    ".messages[].tool_call_id",
    ".messages[].tool_calls[].id",
    ".messages[].tool_calls[].function.name",
    ".messages[].reasoning_details[].id",
    ".messages[].reasoning_details[].tool_call_id",
    ".messages[].reasoning_details[].tool_name",
    ".tools[].function.name",
    ".tool_choice.function.name",
    ".response_format.json_schema.name",
];

const SCHEMA_MEMBERS: [&str; 3] = ["tools", "functions", "response_format"];
const KNOWN_ROLES: [&str; 5] = ["system", "developer", "user", "assistant", "tool"];
const PART_TYPES: [&str; 6] = ["text", "image_url", "input_audio", "input_video", "video_url", "file"];
const PAYLOAD_MEMBERS: [&str; 4] = ["image_url", "input_audio", "video_url", "file"];
const MEDIA_MEMBERS: [&str; 2] = ["images", "audio"];
const NAMED_IN_FINDINGS: [&str; 38] = [
    "messages", "content", "text", "reasoning", "reasoning_details", "refusal", "name", "tool_calls", "tool_call_id", "function", "arguments", "id", "summary", "result", "audio", "transcript", "file",
    "filename", "prompt", "user", "prediction", "stop", "metadata", "session_id", "prompt_cache_key", "trace", "tools", "functions", "description", "parameters", "response_format", "json_schema", "schema",
    "grammar", "plugins", "search_prompt", "rules", "user_location",
];

pub fn exempt_paths() -> Vec<&'static str> {
    EXEMPT_PATHS.iter().chain(&ATTACHMENT_PATHS).copied().collect()
}

pub fn is_identifier(leaf: &Leaf) -> bool {
    let path = request_texts::written_path(&leaf.path);
    IDENTIFIER_PATHS.iter().any(|identifier| identifier.as_bytes() == path.as_slice())
}

pub fn harmless_words(request: &Value) -> Vec<&str> {
    let mut words = HARMLESS_WORDS.to_vec();
    if let Value::Object(members) = request {
        for (_, schema) in members.iter().filter(|(key, _)| SCHEMA_MEMBERS.contains(&key.as_str())) {
            add_member_names(schema, &mut words);
        }
    }
    words
}

fn add_member_names<'a>(value: &'a Value, names: &mut Vec<&'a str>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| add_member_names(item, names)),
        Value::Object(members) => {
            for (key, member) in members {
                if !names.contains(&key.as_str()) {
                    names.push(key.as_str());
                }
                add_member_names(member, names);
            }
        }
        _ => {}
    }
}

fn known_or_other<'a>(value: Option<&'a str>, known: &[&str]) -> &'a str {
    value.filter(|value| known.contains(value)).unwrap_or("other")
}

fn members_named<'a>(value: &'a Value, name: &'a str) -> impl Iterator<Item = &'a Value> {
    let members: &[(String, Value)] = if let Value::Object(members) = value { members } else { &[] };
    members.iter().filter(move |(key, _)| key == name).map(|(_, member)| member)
}

fn role_of(message: &Value) -> &str {
    known_or_other(message.get("role").and_then(Value::as_str), &KNOWN_ROLES)
}

pub fn finding_field(request: &Value, leaf: &Leaf) -> String {
    let mut field = String::new();
    let mut in_messages = false;
    for (depth, step) in leaf.path.iter().enumerate() {
        match step {
            Step::Item(index) if depth == 1 && in_messages => {
                let role = members_named(request, "messages").filter_map(Value::as_array).find_map(|messages| messages.get(*index)).map_or("other", role_of);
                field.push_str(&format!("[{role}]"));
            }
            Step::Item(_) => field.push_str("[]"),
            Step::Member(key) => {
                in_messages = depth == 0 && key == "messages";
                if depth > 0 {
                    field.push('.');
                }
                field.push_str(if NAMED_IN_FINDINGS.contains(&key.as_str()) { key } else { "*" });
            }
        }
    }
    field
}

fn replayed_media(message: &Value) -> impl Iterator<Item = &'static str> {
    MEDIA_MEMBERS.iter().copied().filter(move |name| members_named(message, name).any(|member| !matches!(member, Value::Null)))
}

fn payload_of(part: &Value) -> Option<&'static str> {
    PAYLOAD_MEMBERS.iter().copied().find(|name| members_named(part, name).next().is_some())
}

pub fn attachments(request: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for message in members_named(request, "messages").filter_map(Value::as_array).flatten() {
        let role = role_of(message);
        for part in members_named(message, "content").filter_map(Value::as_array).flatten() {
            let part_type = known_or_other(part.get("type").and_then(Value::as_str), &PART_TYPES);
            if part_type != "text" {
                found.push(format!("messages[{role}].content[{part_type}]"));
            } else if let Some(payload) = payload_of(part) {
                found.push(format!("messages[{role}].content[{payload}]"));
            }
        }
        found.extend(replayed_media(message).map(|name| format!("messages[{role}].{name}")));
    }
    found
}
