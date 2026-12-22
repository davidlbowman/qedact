use json::Value;

use crate::{Attachments, CallerHeaders, Format, Refusal, ReplyFormat, RequestFormat, Route};

fn message_only(refusal: &Refusal) -> Value {
    Value::String(refusal.message.to_string())
}

fn smallest() -> Format {
    Format {
        name: "smallest",
        default_upstream: "http://localhost",
        scanned_routes: &[Route { paths: &["/ask"], upstream_path: "/ask" }],
        passed_routes: &[],
        headers: CallerHeaders::NONE,
        request: RequestFormat::SCANNED_WHOLE,
        reply: ReplyFormat::NEVER_STREAMED,
        error_body: message_only,
    }
}

#[test]
fn a_format_that_declares_only_its_route_has_no_problems() {
    assert_eq!(smallest().problems(), Vec::<String>::new());
}

#[test]
fn names_every_mistake_in_a_format() {
    let mistaken = Format {
        scanned_routes: &[Route { paths: &["ask"], upstream_path: "/ask" }],
        request: RequestFormat {
            exempt_paths: &["model", ".*", ".a..b", ".image", ".caller"],
            identifier_paths: &[".caller"],
            attachments: Attachments { payload_paths: &[".image"], ..Attachments::NONE },
            ..RequestFormat::SCANNED_WHOLE
        },
        ..smallest()
    };
    let problems = mistaken.problems();
    for named in ["/ask", "\"model\"", "\".*\"", "\".a..b\"", ".image is in exempt_paths", ".caller is in exempt_paths"] {
        assert!(problems.iter().any(|problem| problem.contains(named)), "{named}: {problems:?}");
    }
    assert_eq!(problems.len(), 6);
    assert!(Format { scanned_routes: &[], ..smallest() }.problems()[0].contains("nothing would be served"));
}
