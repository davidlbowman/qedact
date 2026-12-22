#[cfg(test)]
mod tests;

use json::Value;
use prompt_format::{Attachments, CallerHeaders, Format, FragmentEnd, PartList, Refusal, ReplyFormat, RequestFormat, Route, StreamFormat};

pub fn format() -> Format {
    Format {
        name: "example",
        default_upstream: "https://notes.example.org/v2",
        scanned_routes: &[Route { paths: &["/v2/replies"], upstream_path: "/replies" }],
        passed_routes: &[],
        headers: CallerHeaders { forwarded: &["X-Api-Key"], naming_the_app: &["X-App"], ..CallerHeaders::NONE },
        request: RequestFormat {
            described_as: "a request for a reply",
            check: has_turns,
            stream_member: "live",
            exempt_paths: &[".engine", ".turns[].speaker", ".turns[].parts[].kind"],
            identifier_paths: &[".caller_id"],
            attachments: Attachments {
                part_lists: &[PartList {
                    path: ".turns[].parts",
                    kind_member: "kind",
                    text_kinds: &["words"],
                    attachment_kinds: &["picture"],
                    payload_members: &["picture"],
                }],
                payload_paths: &[".turns[].parts[].picture.bytes"],
                ..Attachments::NONE
            },
            named_in_findings: &["turns", "parts", "words", "instructions"],
            ..RequestFormat::SCANNED_WHOLE
        },
        reply: ReplyFormat {
            json_members: &["inputs"],
            stream: StreamFormat {
                fragment_paths: &[".piece.words", ".piece.inputs"],
                whole_paths: &[".problem"],
                index_members: &["part"],
                repeated_paths: &[".event", ".part"],
                fragment_ends: &[FragmentEnd { path: ".event", value: Some("part_end") }],
                ..StreamFormat::NO_FRAGMENTS
            },
        },
        error_body,
    }
}

fn has_turns(request: &Value) -> Result<(), &'static str> {
    match request.get("turns") {
        Some(Value::Array(_)) => Ok(()),
        _ => Err("turns must be an array"),
    }
}

fn error_body(refusal: &Refusal) -> Value {
    let problem = vec![("status".to_string(), Value::Number(refusal.status.to_string())), ("says".to_string(), Value::String(refusal.message.to_string()))];
    Value::Object(vec![("problem".to_string(), Value::Object(problem))])
}
