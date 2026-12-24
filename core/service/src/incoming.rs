use std::borrow::Cow;

use http::{Headers, Request};

const UNNAMED_APP: &str = "unnamed-app";
const APP_HEADER: &str = "X-App";
const LONGEST_APP_NAME: usize = 100;

#[derive(Debug, PartialEq)]
pub struct Refusal {
    pub status: u16,
    pub outcome: &'static str,
    pub reason: String,
}

impl Refusal {
    pub fn new(status: u16, outcome: &'static str, reason: impl Into<String>) -> Refusal {
        Refusal { status, outcome, reason: reason.into() }
    }
}

pub fn decoded_body(request: &Request, max_body: usize) -> Result<Cow<'_, [u8]>, Refusal> {
    let mut encodings = request.headers.0.iter().filter(|(name, _)| name.eq_ignore_ascii_case("Content-Encoding")).map(|(_, value)| value.trim());
    let is_named = |encoding: &str, name: &str| encoding.eq_ignore_ascii_case(name);
    match (encodings.next(), encodings.next()) {
        (None, None) => Ok(Cow::Borrowed(request.body.as_slice())),
        (Some(encoding), None) if encoding.is_empty() || is_named(encoding, "identity") => Ok(Cow::Borrowed(request.body.as_slice())),
        (Some(encoding), None) if is_named(encoding, "gzip") => gzip::decompress(&request.body, max_body).map(Cow::Owned).map_err(|error| match error {
            gzip::Error::TooLarge => Refusal::new(413, "too_large", "body too large"),
            gzip::Error::Invalid => Refusal::new(400, "invalid", "bad gzip"),
        }),
        _ => Err(Refusal::new(415, "invalid", "unsupported Content-Encoding; send the body plain or as gzip")),
    }
}

pub fn printable_name(text: &str) -> String {
    text.chars().filter(|character| !character.is_control()).take(LONGEST_APP_NAME).collect::<String>().trim().to_string()
}

pub fn named_app(mut names: impl Iterator<Item = String>) -> String {
    names.find(|name| !name.is_empty()).unwrap_or_else(|| UNNAMED_APP.to_string())
}

pub fn calling_app(headers: &Headers) -> String {
    named_app(headers.get(APP_HEADER).map(printable_name).into_iter())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(encodings: &[&str], body: Vec<u8>) -> Request {
        let mut headers = Headers::new();
        encodings.iter().for_each(|encoding| headers.add("content-encoding", encoding));
        Request { method: "POST".to_string(), target: "/".to_string(), headers, body }
    }

    #[test]
    fn unpacks_gzip_within_the_limit_and_refuses_what_it_cannot_read() {
        let zipped = gzip::compress(&[b'a'; 1000], 6);
        assert_eq!(decoded_body(&request(&["gzip"], zipped.clone()), 1000).ok().map(|body| body.len()), Some(1000));
        assert_eq!(decoded_body(&request(&["gzip"], zipped.clone()), 999).err().map(|refusal| refusal.status), Some(413));
        assert_eq!(decoded_body(&request(&["gzip"], b"plain".to_vec()), 999).err().map(|refusal| refusal.status), Some(400));
        assert_eq!(decoded_body(&request(&["identity", "gzip"], zipped.clone()), 1000).err().map(|refusal| refusal.status), Some(415));
        assert_eq!(decoded_body(&request(&["zstd"], zipped), 1000).err().map(|refusal| refusal.status), Some(415));
        assert_eq!(decoded_body(&request(&[], b"plain".to_vec()), 999).ok().map(Cow::into_owned), Some(b"plain".to_vec()));
    }

    #[test]
    fn reads_the_name_of_an_encoding_in_any_case() {
        let zipped = gzip::compress(&[b'a'; 1000], 6);
        assert_eq!(decoded_body(&request(&["GZIP"], zipped.clone()), 1000).ok().map(|body| body.len()), Some(1000));
        assert_eq!(decoded_body(&request(&[" Gzip "], zipped), 1000).ok().map(|body| body.len()), Some(1000));
        assert_eq!(decoded_body(&request(&["Identity"], b"plain".to_vec()), 999).ok().map(Cow::into_owned), Some(b"plain".to_vec()));
    }

    #[test]
    fn an_app_is_the_first_name_that_prints() {
        assert_eq!(named_app(["\u{7}", " intake\n"].into_iter().map(printable_name)), "intake");
        assert_eq!(named_app(std::iter::empty()), "unnamed-app");
        assert_eq!(printable_name(&"x".repeat(200)).len(), LONGEST_APP_NAME);
    }
}
