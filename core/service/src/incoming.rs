use http::Request;

const UNNAMED_APP: &str = "unnamed-app";
const LONGEST_APP_NAME: usize = 100;

pub struct UnreadableBody {
    pub status: u16,
    pub outcome: &'static str,
    pub reason: &'static str,
}

const UNSUPPORTED_ENCODING: UnreadableBody = UnreadableBody { status: 415, outcome: "invalid", reason: "unsupported Content-Encoding; send the body plain or as gzip" };
const TOO_LARGE: UnreadableBody = UnreadableBody { status: 413, outcome: "too_large", reason: "body too large" };
const BAD_GZIP: UnreadableBody = UnreadableBody { status: 400, outcome: "invalid", reason: "bad gzip" };

pub fn decoded_body(request: &Request, max_body: usize) -> Result<Vec<u8>, UnreadableBody> {
    let mut encodings = request.headers.0.iter().filter(|(name, _)| name.eq_ignore_ascii_case("Content-Encoding")).map(|(_, value)| value.trim());
    match (encodings.next(), encodings.next()) {
        (None | Some("") | Some("identity"), None) => Ok(request.body.clone()),
        (Some("gzip"), None) => gzip::decompress(&request.body, max_body).map_err(|error| match error {
            gzip::Error::TooLarge => TOO_LARGE,
            gzip::Error::Invalid => BAD_GZIP,
        }),
        _ => Err(UNSUPPORTED_ENCODING),
    }
}

pub fn printable_name(text: &str) -> String {
    text.chars().filter(|character| !character.is_control()).take(LONGEST_APP_NAME).collect::<String>().trim().to_string()
}

pub fn named_app(mut names: impl Iterator<Item = String>) -> String {
    names.find(|name| !name.is_empty()).unwrap_or_else(|| UNNAMED_APP.to_string())
}

#[cfg(test)]
mod tests {
    use http::Headers;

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
        assert_eq!(decoded_body(&request(&["gzip"], zipped.clone()), 999).err().map(|error| error.status), Some(413));
        assert_eq!(decoded_body(&request(&["gzip"], b"plain".to_vec()), 999).err().map(|error| error.status), Some(400));
        assert_eq!(decoded_body(&request(&["identity", "gzip"], zipped.clone()), 1000).err().map(|error| error.status), Some(415));
        assert_eq!(decoded_body(&request(&["zstd"], zipped), 1000).err().map(|error| error.status), Some(415));
        assert_eq!(decoded_body(&request(&[], b"plain".to_vec()), 999).ok(), Some(b"plain".to_vec()));
    }

    #[test]
    fn an_app_is_the_first_name_that_prints() {
        assert_eq!(named_app(["\u{7}", " intake\n"].into_iter().map(printable_name)), "intake");
        assert_eq!(named_app(std::iter::empty()), "unnamed-app");
        assert_eq!(printable_name(&"x".repeat(200)).len(), LONGEST_APP_NAME);
    }
}
