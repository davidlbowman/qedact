#[cfg(test)]
mod proxy_tests;
#[cfg(test)]
mod redaction_tests;

use json::Value;
use prompt_format::{Attachments, CallerHeaders, Format, FragmentEnd, ItemLabel, PartList, Refusal, ReplyFormat, RequestFormat, Route, StreamFormat};

pub fn format() -> Format {
    Format {
        name: "openrouter",
        default_upstream: "https://openrouter.ai/api/v1",
        scanned_routes: &[Route { paths: &["/api/v1/chat/completions", "/v1/chat/completions"], upstream_path: "/chat/completions" }],
        passed_routes: &[Route { paths: &["/api/v1/models", "/v1/models"], upstream_path: "/models" }],
        headers: CallerHeaders { forwarded: &["Authorization", "X-Title", "Accept"], forwarded_as_origin: &["HTTP-Referer"], naming_the_app: &["X-Title"] },
        request: RequestFormat {
            described_as: "a chat completions request",
            check: has_messages_or_prompt,
            stream_member: "stream",
            exempt_paths: &EXEMPT_PATHS,
            identifier_paths: &IDENTIFIER_PATHS,
            harmless_words: &HARMLESS_WORDS,
            schema_members: &["tools", "functions", "response_format"],
            attachments: Attachments {
                part_lists: &[PartList {
                    path: ".messages[].content",
                    kind_member: "type",
                    text_kinds: &["text"],
                    attachment_kinds: &["image_url", "input_audio", "input_video", "video_url", "file"],
                    payload_members: &["image_url", "input_audio", "video_url", "file"],
                }],
                media_paths: &[".messages[].images", ".messages[].audio"],
                payload_paths: &PAYLOAD_PATHS,
            },
            item_labels: &[ItemLabel { path: ".messages[]", member: "role", known: &["system", "developer", "user", "assistant", "tool"] }],
            named_in_findings: &NAMED_IN_FINDINGS,
        },
        reply: ReplyFormat {
            json_members: &["arguments"],
            stream: StreamFormat {
                end_marker: Some("[DONE]"),
                fragment_paths: &[
                    ".choices[].delta.content",
                    ".choices[].delta.reasoning",
                    ".choices[].delta.refusal",
                    ".choices[].delta.audio.transcript",
                    ".choices[].delta.reasoning_details[].text",
                    ".choices[].delta.reasoning_details[].summary",
                    ".choices[].delta.reasoning_details[].arguments",
                    ".choices[].delta.reasoning_details[].result",
                    ".choices[].delta.tool_calls[].function.arguments",
                ],
                whole_paths: &[".error", ".choices[].delta.tool_calls[].function.name"],
                index_members: &["index"],
                repeated_paths: &[
                    ".id",
                    ".object",
                    ".created",
                    ".model",
                    ".choices[].index",
                    ".choices[].finish_reason",
                    ".choices[].delta.reasoning_details[].type",
                    ".choices[].delta.reasoning_details[].index",
                    ".choices[].delta.tool_calls[].index",
                ],
                fragment_ends: &[FragmentEnd { path: ".choices[].finish_reason", value: None }],
            },
        },
        error_body,
    }
}

fn has_messages_or_prompt(request: &Value) -> Result<(), &'static str> {
    match (request.get("messages"), request.get("prompt")) {
        (Some(Value::Array(_)), _) | (None, Some(Value::String(_))) => Ok(()),
        (Some(_), _) => Err("messages must be an array"),
        (None, _) => Err("a chat request needs messages or a prompt"),
    }
}

fn object(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(key, member)| (key.to_string(), member)).collect())
}

fn error_body(refusal: &Refusal) -> Value {
    let mut error = vec![("code", Value::Number(refusal.status.to_string())), ("message", Value::String(refusal.message.to_string()))];
    if !refusal.blocked_entities.is_empty() {
        let entities = Value::Array(refusal.blocked_entities.iter().cloned().map(Value::String).collect());
        error.push(("metadata", object(vec![("qedact", object(vec![("blocked_entities", entities)]))])));
    }
    object(vec![("error", object(error))])
}

const EXEMPT_PATHS: [&str; 45] = [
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

const PAYLOAD_PATHS: [&str; 10] = [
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

const NAMED_IN_FINDINGS: [&str; 38] = [
    "messages", "content", "text", "reasoning", "reasoning_details", "refusal", "name", "tool_calls", "tool_call_id", "function", "arguments", "id", "summary", "result", "audio", "transcript", "file",
    "filename", "prompt", "user", "prediction", "stop", "metadata", "session_id", "prompt_cache_key", "trace", "tools", "functions", "description", "parameters", "response_format", "json_schema", "schema",
    "grammar", "plugins", "search_prompt", "rules", "user_location",
];
