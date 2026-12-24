use crate::build_graph::{is_standard_library, path_inside, Crate};
use std::fmt::Write as _;

fn shown_path<'path>(path: &'path str, workspace: &str) -> &'path str {
    path_inside(path, workspace).unwrap_or(path)
}

fn dependency_names(described: &Crate, crates: &[Crate]) -> Vec<String> {
    described
        .dependencies
        .iter()
        .filter(|label| !is_standard_library(label))
        .map(|label| match crates.iter().find(|candidate| &candidate.label == label) {
            Some(found) => found.name.clone(),
            None => label.clone(),
        })
        .collect()
}

pub fn write(crates: &[Crate], workspace: &str) -> String {
    let mut shown: Vec<&Crate> = crates.iter().filter(|described| described.is_workspace_member()).collect();
    shown.sort_by(|left, right| left.directory.cmp(&right.directory).then(left.name.cmp(&right.name)));
    let name_width = shown.iter().map(|described| described.name.len()).max().unwrap_or(0);
    let path_width = shown.iter().map(|described| shown_path(&described.root, workspace).len()).max().unwrap_or(0);
    let mut output = String::new();
    for described in shown {
        let kind = if described.is_binary { "binary " } else { "library" };
        let dependencies = dependency_names(described, crates).join(", ");
        let path = shown_path(&described.root, workspace);
        let _ = write!(output, "{:name_width$}  {kind}  {:path_width$}  {dependencies}\n", described.name, path);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_graph::tests::library;

    #[test]
    fn lists_workspace_crates_with_their_direct_dependencies() {
        let crates = vec![
            library("//libs/json:json", "/work/libs/json", &["@rattle//library/std:std"]),
            library("//core/findings:findings", "/work/core/findings", &["//libs/json:json", "@rattle//examples/zlib:codec"]),
            library("@rattle//examples/zlib:codec", "/rattle/examples/zlib", &[]),
        ];
        let written = write(&crates, "/work");
        let lines: Vec<&str> = written.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("findings"));
        assert!(lines[0].contains("core/findings/src/lib.rs"));
        assert!(lines[0].ends_with("json, codec"));
        assert!(lines[1].trim_end().ends_with("libs/json/src/lib.rs"));
    }
}
