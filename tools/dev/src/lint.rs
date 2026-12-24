#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Language {
    Rust,
    RattleSurface,
    Antt,
}

pub fn language_of(path: &str) -> Option<Language> {
    match path.rsplit_once('.').map(|(_, extension)| extension) {
        Some("rs") => Some(Language::Rust),
        Some("rt") => Some(Language::RattleSurface),
        Some("antt") => Some(Language::Antt),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TokenKind {
    Identifier,
    Punctuation,
    Literal,
    Lifetime,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    text: String,
    line: usize,
    column: usize,
}

const ABBREVIATIONS: &[&str] = &[
    "addr", "arg", "args", "attr", "attrs", "buf", "bufs", "calc", "cb", "cfg", "chk", "cmd", "cmds", "cnt", "col", "cols", "conf", "conn", "ctx",
    "cur", "curr", "dec", "decl", "def", "del", "desc", "dest", "dict", "dir", "dirs", "doc", "docs", "dst", "dur", "el", "elem", "elems", "enc",
    "env", "eps", "err", "errs", "evt", "expr", "ext", "fd", "fmt", "freq", "func", "funcs", "hdr", "hdrs", "idx", "impl", "init", "iter", "kv", "len",
    "lhs", "lib", "lit", "ln", "loc", "lst", "mgr", "misc", "msg", "msgs", "nbr", "num", "nums", "obj", "objs", "op", "ops", "opt", "opts", "param",
    "params", "pkt", "pos", "prev", "proc", "prop", "props", "ptr", "recv", "refs", "rel", "rem", "req", "reqs", "res", "resp", "ret", "rhs",
    "rng", "secs", "seg", "sep", "seq", "sig", "sock", "src", "srv", "stat", "str", "sz", "tmp", "tok", "toks", "txt", "typ", "usr", "util",
    "utils", "val", "vals", "var", "vars", "vec", "vecs", "ws",
];

const SHORT_WORDS: &[&str] = &[
    "a", "an", "as", "ca", "ec", "eq", "ne", "vm", "at", "be", "by", "db", "do", "go", "id", "if", "in", "io", "ip", "is", "it", "me", "ms", "my", "no", "ns", "of", "ok", "on", "or",
    "os", "so", "to", "ui", "up", "us", "we",
];

const STANDARD_CONVENTIONS: &[&str] = &["as_str", "from_str", "to_str", "fmt", "cmp", "len", "iter", "iter_mut", "into_iter", "next"];

const NOT_NAMES: &[&str] = &["_", "self", "Self", "mut", "ref", "box", "in", "true", "false", "crate", "super", "move", "dyn", "impl", "where"];

struct Scanner {
    characters: Vec<char>,
    at: usize,
    line: usize,
    column: usize,
    language: Language,
    tokens: Vec<Token>,
    findings: Vec<Finding>,
}

fn starts_identifier(character: char) -> bool {
    character.is_ascii_alphabetic() || character == '_'
}

fn continues_identifier(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

impl Scanner {
    fn new(text: &str, language: Language) -> Scanner {
        Scanner { characters: text.chars().collect(), at: 0, line: 1, column: 1, language, tokens: Vec::new(), findings: Vec::new() }
    }

    fn peek(&self, offset: usize) -> Option<char> {
        self.characters.get(self.at + offset).copied()
    }

    fn is(&self, offset: usize, expected: char) -> bool {
        self.peek(offset) == Some(expected)
    }

    fn advance(&mut self) {
        if let Some(character) = self.peek(0) {
            self.at += 1;
            if character == '\n' {
                self.line += 1;
                self.column = 1;
            } else {
                self.column += 1;
            }
        }
    }

    fn advance_by(&mut self, count: usize) {
        for _ in 0..count {
            self.advance();
        }
    }

    fn advance_while(&mut self, keep: impl Fn(char) -> bool) {
        while self.peek(0).is_some_and(&keep) {
            self.advance();
        }
    }

    fn comment_opening(&self) -> Option<(&'static str, &'static str)> {
        let slash_comments = self.language != Language::Antt;
        let dash_comments = self.language != Language::Rust;
        if slash_comments && self.is(0, '/') && self.is(1, '/') {
            return Some(("//", "\n"));
        }
        if slash_comments && self.is(0, '/') && self.is(1, '*') {
            return Some(("/*", "*/"));
        }
        if dash_comments && self.is(0, '-') && self.is(1, '-') {
            return Some(("--", "\n"));
        }
        if self.language == Language::Antt && self.is(0, '{') && self.is(1, '-') {
            return Some(("{-", "-}"));
        }
        None
    }

    fn is_at(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(offset, expected)| self.is(offset, expected))
    }

    fn skip_comment(&mut self, opening: &str, closing: &str) {
        let nests = closing != "\n";
        let mut depth = 0;
        while self.peek(0).is_some() {
            if nests && self.is_at(opening) {
                depth += 1;
                self.advance_by(opening.chars().count());
            } else if self.is_at(closing) {
                if !nests {
                    return;
                }
                depth -= 1;
                self.advance_by(closing.chars().count());
                if depth == 0 {
                    return;
                }
            } else {
                self.advance();
            }
        }
    }

    fn skip_quoted(&mut self, quote: char) {
        self.advance();
        while let Some(character) = self.peek(0) {
            self.advance();
            if character == '\\' {
                self.advance();
            } else if character == quote {
                return;
            }
        }
    }

    fn raw_string_hashes(&self, offset: usize) -> Option<usize> {
        let mut hashes = 0;
        while self.is(offset + hashes, '#') {
            hashes += 1;
        }
        if self.is(offset + hashes, '"') { Some(hashes) } else { None }
    }

    fn skip_raw_string(&mut self, prefix_length: usize, hashes: usize) {
        self.advance_by(prefix_length + hashes + 1);
        while self.peek(0).is_some() {
            if self.is(0, '"') && (1..=hashes).all(|offset| self.is(offset, '#')) {
                self.advance_by(hashes + 1);
                return;
            }
            self.advance();
        }
    }

    fn string_prefix_length(&self) -> Option<(usize, Option<usize>)> {
        let first = self.peek(0)?;
        let raw_after = |offset: usize| self.raw_string_hashes(offset).map(|hashes| (offset, Some(hashes)));
        match first {
            '"' => Some((0, None)),
            'r' => raw_after(1),
            'b' | 'c' if self.is(1, '"') => Some((1, None)),
            'b' | 'c' if self.is(1, 'r') => raw_after(2),
            _ => None,
        }
    }

    fn push(&mut self, kind: TokenKind, start: usize, line: usize, column: usize) {
        let text = self.characters[start..self.at].iter().collect();
        self.tokens.push(Token { kind, text, line, column });
    }

    fn scan_rust_token(&mut self, line: usize, column: usize) {
        let start = self.at;
        let current = self.peek(0).unwrap_or_default();
        if let Some((prefix_length, raw)) = self.string_prefix_length() {
            match raw {
                Some(hashes) => self.skip_raw_string(prefix_length, hashes),
                None => {
                    self.advance_by(prefix_length);
                    self.skip_quoted('"');
                }
            }
            return self.push(TokenKind::Literal, start, line, column);
        }
        if current == 'b' && self.is(1, '\'') {
            self.advance();
            self.skip_quoted('\'');
            return self.push(TokenKind::Literal, start, line, column);
        }
        if current == '\'' {
            if self.is(1, '\\') || self.is(2, '\'') {
                self.skip_quoted('\'');
                return self.push(TokenKind::Literal, start, line, column);
            }
            self.advance();
            self.advance_while(continues_identifier);
            return self.push(TokenKind::Lifetime, start, line, column);
        }
        if current == 'r' && self.is(1, '#') && self.peek(2).is_some_and(starts_identifier) {
            self.advance_by(2);
            let name_start = self.at;
            self.advance_while(continues_identifier);
            return self.push(TokenKind::Identifier, name_start, line, column + 2);
        }
        if starts_identifier(current) {
            self.advance_while(continues_identifier);
            return self.push(TokenKind::Identifier, start, line, column);
        }
        if current.is_ascii_digit() {
            while let Some(character) = self.peek(0) {
                let continues_fraction = character == '.' && self.peek(1).is_some_and(|next| next.is_ascii_digit());
                if !(continues_identifier(character) || continues_fraction) {
                    break;
                }
                self.advance();
            }
            return self.push(TokenKind::Literal, start, line, column);
        }
        self.advance();
        self.push(TokenKind::Punctuation, start, line, column);
    }

    fn scan(&mut self) {
        while let Some(current) = self.peek(0) {
            let (line, column) = (self.line, self.column);
            if current.is_whitespace() {
                self.advance();
                continue;
            }
            if let Some((opening, closing)) = self.comment_opening() {
                self.skip_comment(opening, closing);
                self.findings.push(Finding { line, column, message: format!("a comment (`{opening}`); this codebase has none, so say it with names") });
                continue;
            }
            if self.language == Language::Antt {
                if current == '"' {
                    self.skip_quoted('"');
                } else {
                    self.advance();
                }
                continue;
            }
            self.scan_rust_token(line, column);
        }
    }
}

fn is_punctuation(token: Option<&Token>, expected: &str) -> bool {
    token.is_some_and(|found| found.kind == TokenKind::Punctuation && found.text == expected)
}

fn is_identifier(token: Option<&Token>, expected: &str) -> bool {
    token.is_some_and(|found| found.kind == TokenKind::Identifier && found.text == expected)
}

fn is_single_colon(tokens: &[Token], index: usize) -> bool {
    let before = index.checked_sub(1).and_then(|previous| tokens.get(previous));
    is_punctuation(tokens.get(index), ":") && !is_punctuation(tokens.get(index + 1), ":") && !is_punctuation(before, ":")
}

fn is_binding_candidate(token: &Token) -> bool {
    token.kind == TokenKind::Identifier
        && token.text.chars().next().is_some_and(|first| first.is_ascii_lowercase() || first == '_')
        && !NOT_NAMES.contains(&token.text.as_str())
}

fn depth_change(token: &Token) -> i32 {
    match (token.kind, token.text.as_str()) {
        (TokenKind::Punctuation, "(" | "[" | "{") => 1,
        (TokenKind::Punctuation, ")" | "]" | "}") => -1,
        _ => 0,
    }
}

fn matching_close(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        depth += depth_change(token);
        if depth == 0 {
            return index;
        }
    }
    tokens.len()
}

fn next_identifier(tokens: &[Token], from: usize) -> Option<usize> {
    let mut index = from;
    while is_identifier(tokens.get(index), "mut") {
        index += 1;
    }
    if tokens.get(index).is_some_and(|token| token.kind == TokenKind::Identifier) { Some(index) } else { None }
}

fn skip_generics(tokens: &[Token], from: usize) -> usize {
    if !is_punctuation(tokens.get(from), "<") {
        return from;
    }
    let mut depth = 0;
    for (index, token) in tokens.iter().enumerate().skip(from) {
        if token.kind == TokenKind::Punctuation && token.text == "<" {
            depth += 1;
        } else if token.kind == TokenKind::Punctuation && token.text == ">" && !is_punctuation(tokens.get(index - 1), "-") {
            depth -= 1;
            if depth == 0 {
                return index + 1;
            }
        }
    }
    tokens.len()
}

fn pattern_bindings(tokens: &[Token], from: usize, ends: &dyn Fn(&[Token], usize) -> bool) -> Vec<usize> {
    let mut found = Vec::new();
    let mut depth = 0;
    let mut index = from;
    while index < tokens.len() {
        if depth == 0 && ends(tokens, index) {
            break;
        }
        if depth == 0 && is_single_colon(tokens, index) {
            while index < tokens.len() && !(depth == 0 && (is_punctuation(tokens.get(index), ",") || ends(tokens, index))) {
                depth += depth_change(&tokens[index]);
                index += 1;
            }
            continue;
        }
        depth += depth_change(&tokens[index]);
        if depth < 0 {
            break;
        }
        let followed_by_path_or_call = is_punctuation(tokens.get(index + 1), "(") || is_punctuation(tokens.get(index + 1), "{") || (is_punctuation(tokens.get(index + 1), ":") && is_punctuation(tokens.get(index + 2), ":"));
        if is_binding_candidate(&tokens[index]) && !followed_by_path_or_call {
            found.push(index);
        }
        index += 1;
    }
    found
}

fn parameters(tokens: &[Token], open: usize) -> Vec<usize> {
    let close = matching_close(tokens, open);
    (open + 1..close)
        .filter(|&index| is_binding_candidate(&tokens[index]) && is_single_colon(tokens, index + 1))
        .filter(|&index| {
            let before = &tokens[index - 1];
            matches!(before.text.as_str(), "(" | "," | "mut")
        })
        .collect()
}

fn body_fields(tokens: &[Token], open: usize, is_enum: bool) -> Vec<usize> {
    let close = matching_close(tokens, open);
    let mut found = Vec::new();
    let mut depth = 0;
    for index in open..close {
        depth += depth_change(&tokens[index]);
        if index == open {
            continue;
        }
        let token = &tokens[index];
        if token.kind != TokenKind::Identifier || NOT_NAMES.contains(&token.text.as_str()) {
            continue;
        }
        let before = tokens[index - 1].text.as_str();
        let is_field = is_single_colon(tokens, index + 1) && matches!(before, "{" | "," | "pub" | ")" | "]");
        let is_variant = is_enum && depth == 1 && matches!(before, "{" | "," | "]");
        if is_field || is_variant {
            found.push(index);
        }
    }
    found
}

fn starts_closure(tokens: &[Token], index: usize) -> bool {
    if !is_punctuation(tokens.get(index), "|") || is_punctuation(tokens.get(index + 1), "|") {
        return false;
    }
    let Some(before) = index.checked_sub(1).and_then(|previous| tokens.get(previous)) else { return false };
    match before.kind {
        TokenKind::Punctuation => matches!(before.text.as_str(), "(" | "," | "=" | "{" | ";" | ">"),
        TokenKind::Identifier => matches!(before.text.as_str(), "move" | "return"),
        _ => false,
    }
}

fn declared_names(tokens: &[Token]) -> Vec<usize> {
    let mut declared = Vec::new();
    for index in 0..tokens.len() {
        let token = &tokens[index];
        if starts_closure(tokens, index) {
            declared.extend(pattern_bindings(tokens, index + 1, &|tokens, at| is_punctuation(tokens.get(at), "|")));
            continue;
        }
        if token.kind != TokenKind::Identifier {
            continue;
        }
        match token.text.as_str() {
            "let" => declared.extend(pattern_bindings(tokens, index + 1, &|tokens, at| {
                is_punctuation(tokens.get(at), "=") || is_punctuation(tokens.get(at), ";") || is_single_colon(tokens, at) || is_identifier(tokens.get(at), "else")
            })),
            "fn" => {
                let Some(name) = next_identifier(tokens, index + 1) else { continue };
                declared.push(name);
                let open = skip_generics(tokens, name + 1);
                if is_punctuation(tokens.get(open), "(") {
                    declared.extend(parameters(tokens, open));
                }
            }
            "struct" | "union" | "enum" => {
                let Some(name) = next_identifier(tokens, index + 1) else { continue };
                declared.push(name);
                let mut open = skip_generics(tokens, name + 1);
                while open < tokens.len() && !is_punctuation(tokens.get(open), "{") && !is_punctuation(tokens.get(open), ";") && !is_punctuation(tokens.get(open), "(") {
                    open += 1;
                }
                if is_punctuation(tokens.get(open), "{") {
                    declared.extend(body_fields(tokens, open, token.text == "enum"));
                }
            }
            "trait" | "type" | "const" | "static" | "mod" => {
                let Some(name) = next_identifier(tokens, index + 1) else { continue };
                if !matches!(tokens[name].text.as_str(), "fn" | "unsafe" | "extern" | "async") {
                    declared.push(name);
                }
            }
            "for" if !is_punctuation(tokens.get(index + 1), "<") => {
                let ends_at_in = |tokens: &[Token], at: usize| is_identifier(tokens.get(at), "in") || is_punctuation(tokens.get(at), "{") || is_punctuation(tokens.get(at), ";");
                let bindings = pattern_bindings(tokens, index + 1, &ends_at_in);
                let reaches_in = bindings.last().map_or(index + 1, |last| last + 1);
                let mut probe = reaches_in;
                while probe < tokens.len() && !ends_at_in(tokens, probe) {
                    probe += 1;
                }
                if is_identifier(tokens.get(probe), "in") {
                    declared.extend(bindings);
                }
            }
            _ => {}
        }
    }
    declared.sort();
    declared.dedup();
    declared
}

pub fn words(identifier: &str) -> Vec<String> {
    let mut found = Vec::new();
    for part in identifier.split('_').filter(|part| !part.is_empty()) {
        let characters: Vec<char> = part.chars().collect();
        let mut start = 0;
        for index in 1..characters.len() {
            let previous = characters[index - 1];
            let current = characters[index];
            let next_is_lowercase = characters.get(index + 1).is_some_and(|next| next.is_ascii_lowercase());
            let lower_to_upper = previous.is_ascii_lowercase() && current.is_ascii_uppercase();
            let acronym_ends = previous.is_ascii_uppercase() && current.is_ascii_uppercase() && next_is_lowercase;
            if lower_to_upper || acronym_ends {
                found.push(characters[start..index].iter().collect::<String>().to_lowercase());
                start = index;
            }
        }
        found.push(characters[start..].iter().collect::<String>().to_lowercase());
    }
    found
}

pub fn judge(identifier: &str) -> Option<String> {
    let trimmed = identifier.trim_matches('_');
    if trimmed.is_empty() || STANDARD_CONVENTIONS.contains(&trimmed) {
        return None;
    }
    if trimmed.chars().count() == 1 && trimmed.chars().all(|character| character.is_ascii_lowercase()) {
        return Some(format!("`{identifier}` is one letter; name what it holds"));
    }
    for word in words(trimmed) {
        if word.chars().any(|character| character.is_ascii_digit()) || SHORT_WORDS.contains(&word.as_str()) {
            continue;
        }
        if ABBREVIATIONS.contains(&word.as_str()) || word.chars().count() <= 2 {
            return Some(format!("`{word}` in `{identifier}` is short for a word; write the word"));
        }
    }
    None
}

pub fn check(text: &str, language: Language) -> Vec<Finding> {
    let mut scanner = Scanner::new(text, language);
    scanner.scan();
    let mut findings = scanner.findings;
    for index in declared_names(&scanner.tokens) {
        let token = &scanner.tokens[index];
        if let Some(message) = judge(&token.text) {
            findings.push(Finding { line: token.line, column: token.column, message });
        }
    }
    findings.sort_by_key(|finding| (finding.line, finding.column));
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(text: &str, language: Language) -> Vec<(usize, usize, String)> {
        check(text, language).into_iter().map(|finding| (finding.line, finding.column, finding.message)).collect()
    }

    #[test]
    fn finds_comments_outside_strings() {
        let text = "fn main() {\n    let url = \"http://example.com\"; // why\n    let raw = r#\"/* not */\"#;\n    /* nested /* deep */ still */\n}\n";
        let found = messages(text, Language::Rust);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].0, found[0].1), (2, 37));
        assert_eq!((found[1].0, found[1].1), (4, 5));
    }

    #[test]
    fn finds_dash_comments_in_rattle_surface_and_antt_only() {
        assert_eq!(messages("fn negate() -> i32 { -1 - -1 }\n", Language::RattleSurface).len(), 0);
        assert_eq!(messages("fn zero()\n    ensures { result ≡ 0 } -- note\n{}\n", Language::RattleSurface).len(), 1);
        assert_eq!(messages("def x := \"--\"\n{- block -}\n-- line\n", Language::Antt).len(), 2);
    }

    #[test]
    fn tells_lifetimes_from_characters() {
        let text = "fn first<'a>(items: &'a [char]) -> char { if items.is_empty() { '\\'' } else { 'x' } }\n";
        assert!(messages(text, Language::Rust).is_empty());
    }

    #[test]
    fn flags_abbreviated_and_one_letter_names_it_declares() {
        let text = "struct Request { ctx: u8, body: u8 }\nfn handle(req: &Request, count: usize) {\n    let (i, total) = (0, 1);\n    let parsed = items.iter().map(|x| x + 1).filter(|count: &usize| *count > 0);\n    for idx in 0..count {}\n    call(ctx, cfg);\n}\n";
        let found: Vec<String> = messages(text, Language::Rust).into_iter().map(|(line, _, message)| format!("{line} {message}")).collect();
        assert_eq!(
            found,
            vec![
                "1 `ctx` in `ctx` is short for a word; write the word",
                "2 `req` in `req` is short for a word; write the word",
                "3 `i` is one letter; name what it holds",
                "4 `x` is one letter; name what it holds",
                "5 `idx` in `idx` is short for a word; write the word",
            ]
        );
    }

    #[test]
    fn reads_types_in_closures_and_const_functions_as_no_names() {
        let text = "const fn table() -> u8 { 0 }\nfn label() { let origin = |field: &str, other: Vec<u8>| field.len(); }\nfn as_str(&self) -> &str { \"\" }\n";
        assert!(messages(text, Language::Rust).is_empty());
    }

    #[test]
    fn leaves_acronyms_numbers_and_words_alone() {
        assert_eq!(judge("http_request_id"), None);
        assert_eq!(judge("sha256_digest"), None);
        assert_eq!(judge("TlsServerConfig"), None);
        assert_eq!(words("HTTPServerError"), vec!["http", "server", "error"]);
        assert!(judge("max_buf_size").is_some());
    }

    #[test]
    fn reads_the_language_from_the_extension() {
        assert_eq!(language_of("detect/splice/src/lib.rt"), Some(Language::RattleSurface));
        assert_eq!(language_of("proofs/Lib.antt"), Some(Language::Antt));
        assert_eq!(language_of("README.md"), None);
    }
}
