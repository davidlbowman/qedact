use crypto::digest::Digest;
use crypto::sha2::Sha256;

pub const PAGE: &str = include_str!("page.html");

fn between<'text>(text: &'text str, open: &str, close: &str) -> &'text str {
    let start = text.find(open).map_or(text.len(), |at| at + open.len());
    let end = text[start..].find(close).map_or(text.len(), |at| start + at);
    &text[start..end]
}

fn source_hash(source: &str) -> String {
    format!("'sha256-{}'", base64::encode(&Sha256::digest(source.as_bytes())))
}

pub fn content_security_policy(page: &str) -> String {
    let script = source_hash(between(page, "<script>", "</script>"));
    let style = source_hash(between(page, "<style>", "</style>"));
    format!(
        "default-src 'none'; script-src {script}; style-src {style}; img-src data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'"
    )
}
