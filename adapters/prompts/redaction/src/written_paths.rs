pub const ITEMS: &str = "[]";

pub fn member_below(path: &str, key: &str) -> String {
    format!("{path}.{key}")
}

pub fn items_below(path: &str) -> String {
    format!("{path}{ITEMS}")
}

pub fn is_at_or_below(path: &str, above: &str) -> bool {
    path.strip_prefix(above).is_some_and(|rest| rest.is_empty() || rest.starts_with('.') || rest.starts_with('['))
}

pub fn enclosing_item(path: &str) -> &str {
    path.rfind(ITEMS).map_or("", |start| &path[..start + ITEMS.len()])
}

pub fn first_member_below<'path>(path: &'path str, item: &str) -> Option<&'path str> {
    path.strip_prefix(item)?.strip_prefix('.')?.split(['.', '[']).next()
}

pub enum PatternStep<'path> {
    Member(&'path str),
    Items,
}

pub fn pattern_steps(path: &str) -> Vec<PatternStep<'_>> {
    let mut steps = Vec::new();
    for written in path.split('.').skip(1) {
        let name = written.trim_end_matches(ITEMS);
        steps.push(PatternStep::Member(name));
        for _ in 0..(written.len() - name.len()) / ITEMS.len() {
            steps.push(PatternStep::Items);
        }
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_written_paths() {
        assert!(is_at_or_below(".error.message", ".error") && is_at_or_below(".errors[]", ".errors") && !is_at_or_below(".errors", ".error"));
        assert!(is_at_or_below(".anything", "") && is_at_or_below("", ""));
        assert_eq!(enclosing_item(".choices[].delta.tool_calls[].function"), ".choices[].delta.tool_calls[]");
        assert_eq!(enclosing_item(".type"), "");
        assert_eq!(first_member_below(".choices[].delta.tool_calls[].id", ".choices[]"), Some("delta"));
        assert_eq!(first_member_below(".choices[].delta", ".choices[].delta"), None);
        assert_eq!(pattern_steps(".rows[][].cell").len(), 4);
    }
}
