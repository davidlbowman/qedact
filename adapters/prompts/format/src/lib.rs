mod problems;
#[cfg(test)]
mod tests;

use json::Value;

pub struct Format {
    pub name: &'static str,
    pub default_upstream: &'static str,
    pub scanned_routes: &'static [Route],
    pub passed_routes: &'static [Route],
    pub headers: CallerHeaders,
    pub request: RequestFormat,
    pub reply: ReplyFormat,
    pub error_body: fn(&Refusal) -> Value,
}

pub struct Route {
    pub paths: &'static [&'static str],
    pub upstream_path: &'static str,
}

pub struct CallerHeaders {
    pub forwarded: &'static [&'static str],
    pub forwarded_as_origin: &'static [&'static str],
    pub naming_the_app: &'static [&'static str],
}

pub struct RequestFormat {
    pub described_as: &'static str,
    pub check: fn(&Value) -> Result<(), &'static str>,
    pub stream_member: &'static str,
    pub exempt_paths: &'static [&'static str],
    pub identifier_paths: &'static [&'static str],
    pub harmless_words: &'static [&'static str],
    pub schema_members: &'static [&'static str],
    pub attachments: Attachments,
    pub item_labels: &'static [ItemLabel],
    pub named_in_findings: &'static [&'static str],
}

pub struct Attachments {
    pub part_lists: &'static [PartList],
    pub media_paths: &'static [&'static str],
    pub payload_paths: &'static [&'static str],
}

pub struct PartList {
    pub path: &'static str,
    pub kind_member: &'static str,
    pub text_kinds: &'static [&'static str],
    pub attachment_kinds: &'static [&'static str],
    pub payload_members: &'static [&'static str],
}

pub struct ItemLabel {
    pub path: &'static str,
    pub member: &'static str,
    pub known: &'static [&'static str],
}

pub struct ReplyFormat {
    pub json_members: &'static [&'static str],
    pub stream: StreamFormat,
}

pub struct StreamFormat {
    pub end_marker: Option<&'static str>,
    pub fragment_paths: &'static [&'static str],
    pub whole_paths: &'static [&'static str],
    pub index_members: &'static [&'static str],
    pub repeated_paths: &'static [&'static str],
    pub fragment_ends: &'static [FragmentEnd],
}

pub struct FragmentEnd {
    pub path: &'static str,
    pub value: Option<&'static str>,
}

pub struct Refusal<'reason> {
    pub status: u16,
    pub message: &'reason str,
    pub blocked_entities: &'reason [String],
}

impl CallerHeaders {
    pub const NONE: CallerHeaders = CallerHeaders { forwarded: &[], forwarded_as_origin: &[], naming_the_app: &[] };
}

impl Attachments {
    pub const NONE: Attachments = Attachments { part_lists: &[], media_paths: &[], payload_paths: &[] };
}

impl RequestFormat {
    pub const SCANNED_WHOLE: RequestFormat = RequestFormat {
        described_as: "a JSON object",
        check: any_object,
        stream_member: "stream",
        exempt_paths: &[],
        identifier_paths: &[],
        harmless_words: &[],
        schema_members: &[],
        attachments: Attachments::NONE,
        item_labels: &[],
        named_in_findings: &[],
    };
}

impl ReplyFormat {
    pub const NEVER_STREAMED: ReplyFormat = ReplyFormat { json_members: &[], stream: StreamFormat::NO_FRAGMENTS };
}

impl StreamFormat {
    pub const NO_FRAGMENTS: StreamFormat =
        StreamFormat { end_marker: None, fragment_paths: &[], whole_paths: &[], index_members: &["index"], repeated_paths: &[], fragment_ends: &[] };
}

fn any_object(_: &Value) -> Result<(), &'static str> {
    Ok(())
}
