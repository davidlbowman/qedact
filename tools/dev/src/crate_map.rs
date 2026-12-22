use crate::build_graph::{is_standard_library, Crate};

fn shown_path(path: &str, workspace: &str) -> String {
    match path.strip_prefix(workspace) {
        Some(inside) => inside.trim_start_matches('/').to_string(),
        None => path.to_string(),
    }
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
        output.push_str(&format!("{:name_width$}  {kind}  {:path_width$}  {dependencies}\n", described.name, path));
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_graph::DEFAULT_EDITION;

    fn described(label: &str, directory: &str, dependencies: &[&str]) -> Crate {
        Crate {
            label: label.to_string(),
            name: label.rsplit(':').next().unwrap().to_string(),
            root: format!("{directory}/src/lib.rs"),
            directory: directory.to_string(),
            dependencies: dependencies.iter().map(|label| label.to_string()).collect(),
            edition: DEFAULT_EDITION.to_string(),
            features: Vec::new(),
            environment: Vec::new(),
            is_binary: false,
        }
    }

    #[test]
    fn lists_workspace_crates_with_their_direct_dependencies() {
        let crates = vec![
            described("//libs/json:json", "/work/libs/json", &["@rattle//library/std:std"]),
            described("//core/findings:findings", "/work/core/findings", &["//libs/json:json", "@rattle//examples/zlib:codec"]),
            described("@rattle//examples/zlib:codec", "/rattle/examples/zlib", &[]),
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
