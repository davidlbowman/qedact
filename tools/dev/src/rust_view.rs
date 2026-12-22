use crate::build_graph::{path_inside, Crate};

pub const STUB_FOLDER: &str = ".rust-analyzer/stubs";
const CLAUSES: &[&str] = &["requires", "ensures", "invariant", "decreases"];
const GHOST: &str = "ghost";
const SURFACE_EXTENSION: &str = ".rt";

fn skip_while(characters: &[char], start: usize, skips: impl Fn(char) -> bool) -> usize {
    characters[start..].iter().position(|&character| !skips(character)).map_or(characters.len(), |count| start + count)
}

fn identifier_end(characters: &[char], start: usize) -> usize {
    skip_while(characters, start, |character| character.is_ascii_alphanumeric() || character == '_')
}

fn skip_spaces_on_the_line(characters: &[char], start: usize) -> usize {
    skip_while(characters, start, |character| character != '\n' && character.is_whitespace())
}

fn skip_whitespace(characters: &[char], start: usize) -> usize {
    skip_while(characters, start, char::is_whitespace)
}

fn matching_close(characters: &[char], open: usize, opening: char, closing: char) -> Option<usize> {
    let mut depth = 0;
    for (index, &character) in characters.iter().enumerate().skip(open) {
        if character == opening {
            depth += 1;
        } else if character == closing {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn contract_end(characters: &[char], start: usize) -> Option<usize> {
    if characters[start..].starts_with(&['#', '!', '[']) {
        return matching_close(characters, start + 2, '[', ']');
    }
    let word_end = identifier_end(characters, start);
    let word: String = characters[start..word_end].iter().collect();
    if CLAUSES.contains(&word.as_str()) {
        let mut cursor = skip_spaces_on_the_line(characters, word_end);
        let name_end = identifier_end(characters, cursor);
        cursor = skip_spaces_on_the_line(characters, name_end);
        if characters.get(cursor) == Some(&'{') {
            return matching_close(characters, cursor, '{', '}');
        }
    }
    if word == GHOST {
        let mut cursor = skip_spaces_on_the_line(characters, word_end);
        let field_name_end = identifier_end(characters, cursor);
        let is_field = field_name_end > cursor && characters.get(skip_spaces_on_the_line(characters, field_name_end)) == Some(&':');
        if is_field {
            cursor = skip_spaces_on_the_line(characters, skip_spaces_on_the_line(characters, field_name_end) + 1);
        }
        if characters.get(cursor) == Some(&'{') {
            let close = matching_close(characters, cursor, '{', '}')?;
            let after = skip_whitespace(characters, close + 1);
            let separator = if is_field { ',' } else { ';' };
            return Some(if characters.get(after) == Some(&separator) { after } else { close });
        }
    }
    None
}

pub fn rust_view(text: &str) -> String {
    let mut characters: Vec<char> = text.chars().collect();
    let mut index = 0;
    let mut at_line_start = true;
    while index < characters.len() {
        let character = characters[index];
        if character == '\n' {
            at_line_start = true;
        } else if !character.is_whitespace() {
            if at_line_start && let Some(end) = contract_end(&characters, index) {
                for position in index..=end {
                    if characters[position] != '\n' {
                        characters[position] = ' ';
                    }
                }
                index = end;
            }
            at_line_start = false;
        }
        index += 1;
    }
    characters.into_iter().collect()
}

fn relative_to<'a>(path: &'a str, workspace: &str) -> &'a str {
    path_inside(path, workspace).unwrap_or_else(|| path.trim_start_matches('/'))
}

fn surface_files(directory: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut waiting = vec![directory.to_string()];
    while let Some(folder) = waiting.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path().to_string_lossy().into_owned();
            let is_folder = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            if is_folder {
                waiting.push(path);
            } else if path.ends_with(SURFACE_EXTENSION) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn stub_path(path: &str, workspace: &str) -> String {
    let relative = relative_to(path, workspace);
    let without_extension = relative.strip_suffix(SURFACE_EXTENSION).unwrap_or(relative);
    format!("{workspace}/{STUB_FOLDER}/{without_extension}.rs")
}

pub fn write_stubs(crates: &mut [Crate], workspace: &str) -> Result<usize, String> {
    let mut written = 0;
    for described in crates.iter_mut().filter(|described| described.root.ends_with(SURFACE_EXTENSION)) {
        for path in surface_files(&described.directory) {
            let text = std::fs::read_to_string(&path).map_err(|error| format!("{path}: {error}"))?;
            let stub = stub_path(&path, workspace);
            if let Some((folder, _)) = stub.rsplit_once('/') {
                std::fs::create_dir_all(folder).map_err(|error| format!("{folder}: {error}"))?;
            }
            std::fs::write(&stub, rust_view(&text)).map_err(|error| format!("{stub}: {error}"))?;
            written += 1;
        }
        described.root = stub_path(&described.root, workspace);
        described.directory = format!("{workspace}/{STUB_FOLDER}/{}", relative_to(&described.directory, workspace));
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SURFACE: &str = "#![targets(\"x86_64-linux\")]\n\nghost { from native.List use get_or };\n#![total]\n\npub fn redact(text: &[u8], fallback: &[u8]) -> Vec<u8>\n    requires { fits text.now ≡ true }\n    ensures hides {\n        (other : List ℕ) → { x : ℕ } ≡ other\n    }\n{\n    let ensures_nothing = 1;\n    text.to_vec()\n}\n";

    #[test]
    fn blanks_contracts_and_keeps_every_line_where_it_was() {
        let view = rust_view(SURFACE);
        assert_eq!(view.lines().count(), SURFACE.lines().count());
        assert!(!view.contains("ensures hides"));
        assert!(!view.contains("requires"));
        assert!(!view.contains("ghost"));
        assert!(!view.contains("#!["));
        assert!(view.contains("pub fn redact(text: &[u8], fallback: &[u8]) -> Vec<u8>"));
        assert!(view.contains("    let ensures_nothing = 1;"));
        let line_of = |text: &str, needle: &str| text.lines().position(|line| line.contains(needle));
        assert_eq!(line_of(&view, "text.to_vec()"), line_of(SURFACE, "text.to_vec()"));
    }

    #[test]
    fn blanks_ghost_fields_with_their_comma() {
        let view = rust_view("pub struct Encoded {\n    bytes: Vec<u8>,\n    ghost well_formed: { specs.is_message bytes ≡ true },\n}\n");
        assert_eq!(view.lines().nth(2).map(str::trim), Some(""));
        assert!(view.contains("    bytes: Vec<u8>,"));
    }

    #[test]
    fn places_stubs_under_the_workspace_by_their_relative_path() {
        assert_eq!(stub_path("/work/detect/splice/src/lib.rt", "/work"), "/work/.rust-analyzer/stubs/detect/splice/src/lib.rs");
    }
}
