pub fn path(name: &str) -> String {
    format!("{}/{name}", std::env::var("TEST_TMPDIR").unwrap_or_else(|_| "/tmp".to_string()))
}
