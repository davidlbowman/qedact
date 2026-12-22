use http::Headers;
use prompt_format::CallerHeaders;

const UNNAMED_APP: &str = "unnamed-app";
const LONGEST_APP_NAME: usize = 100;

fn printable(text: &str) -> String {
    text.chars().filter(|character| !character.is_control()).take(LONGEST_APP_NAME).collect::<String>().trim().to_string()
}

fn host_of(url: &str) -> &str {
    let without_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    without_scheme.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("")
}

pub fn calling_app(format: &CallerHeaders, headers: &Headers) -> String {
    let named = format.naming_the_app.iter().filter_map(|name| headers.get(name)).map(printable);
    let hosts = format.forwarded_as_origin.iter().filter_map(|name| headers.get(name)).map(|url| printable(host_of(url)));
    named.chain(hosts).find(|name| !name.is_empty()).unwrap_or_else(|| UNNAMED_APP.to_string())
}

fn origin_of(url: &str) -> Option<String> {
    let (scheme, _) = url.split_once("://")?;
    let host = host_of(url);
    if !["http", "https"].contains(&scheme) || host.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host}"))
}

pub fn forwarded_headers(format: &CallerHeaders, headers: &Headers) -> Headers {
    let mut forwarded = Headers::new();
    for name in format.forwarded {
        if let Some(value) = headers.get(name) {
            forwarded.add(name, value);
        }
    }
    for name in format.forwarded_as_origin {
        if let Some(origin) = headers.get(name).and_then(origin_of) {
            forwarded.add(name, &origin);
        }
    }
    forwarded
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADERS: CallerHeaders = CallerHeaders { forwarded: &["Authorization"], forwarded_as_origin: &["HTTP-Referer"], naming_the_app: &["X-Title"] };

    #[test]
    fn names_the_calling_app_from_its_title_or_referer() {
        let mut headers = Headers::new();
        assert_eq!(calling_app(&HEADERS, &headers), "unnamed-app");
        headers.add("HTTP-Referer", "https://intake.example.org/chat?x=1");
        assert_eq!(calling_app(&HEADERS, &headers), "intake.example.org");
        headers.add("X-Title", "Intake Assistant");
        assert_eq!(calling_app(&HEADERS, &headers), "Intake Assistant");
        assert_eq!(calling_app(&CallerHeaders::NONE, &headers), "unnamed-app");
    }

    #[test]
    fn forwards_only_the_origin_of_a_referer() {
        assert_eq!(origin_of("https://intake.example.org/patients/Ada-Okafor?ssn=1").as_deref(), Some("https://intake.example.org"));
        assert_eq!(origin_of("http://ada:secret@localhost:3000#x").as_deref(), Some("http://localhost:3000"));
        assert_eq!(origin_of("Ada Okafor"), None);
        assert_eq!(origin_of("https:///patients"), None);
    }

    #[test]
    fn forwards_no_header_the_format_leaves_out() {
        let mut headers = Headers::new();
        headers.add("Authorization", "Bearer test-key");
        headers.add("Cookie", "patient=ada");
        headers.add("HTTP-Referer", "https://intake.example.org/patients/ada");
        let forwarded = forwarded_headers(&HEADERS, &headers);
        assert_eq!(forwarded.get("Authorization"), Some("Bearer test-key"));
        assert_eq!(forwarded.get("HTTP-Referer"), Some("https://intake.example.org"));
        assert_eq!(forwarded.get("Cookie"), None);
    }
}
