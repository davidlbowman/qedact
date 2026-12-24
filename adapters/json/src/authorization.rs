use crypto::constant_time;
use crypto::digest::Digest;
use crypto::sha2::Sha256;
use http::Headers;

const SCHEME: &str = "Bearer ";

fn presented_token(headers: &Headers) -> Option<&str> {
    let authorization = headers.get("Authorization")?;
    let scheme = authorization.get(..SCHEME.len())?;
    scheme.eq_ignore_ascii_case(SCHEME).then(|| authorization[SCHEME.len()..].trim())
}

pub fn is_authorized(expected: Option<&str>, headers: &Headers) -> bool {
    let Some(expected) = expected else { return true };
    let digest = |token: &str| Sha256::digest(token.as_bytes());
    presented_token(headers).is_some_and(|token| constant_time::equal(&digest(token), &digest(expected)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_token_is_let_in() {
        let with = |value: &str| {
            let mut headers = Headers::new();
            headers.add("authorization", value);
            is_authorized(Some("test-token"), &headers)
        };
        assert!(with("Bearer test-token") && with("bearer test-token"));
        for wrong in ["Bearer test-toke", "Bearer test-token2", "Bearer ", "Basic test-token", "test-token", ""] {
            assert!(!with(wrong), "{wrong}");
        }
        assert!(!is_authorized(Some("test-token"), &Headers::new()) && is_authorized(None, &Headers::new()));
    }
}
