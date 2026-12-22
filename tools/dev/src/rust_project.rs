use json::Value;

use crate::build_graph::{is_standard_library, Crate};

const SYSROOT_SOURCE_BELOW_SYSROOT: &str = "lib/rustlib/src/rust/library";

fn text(value: &str) -> Value {
    Value::String(value.to_string())
}

fn texts(values: impl IntoIterator<Item = String>) -> Value {
    Value::Array(values.into_iter().map(Value::String).collect())
}

fn member(key: &str, value: Value) -> (String, Value) {
    (key.to_string(), value)
}

fn conditions(described: &Crate) -> Value {
    let features = described.features.iter().map(|feature| format!("feature=\"{feature}\""));
    texts(["test".to_string(), "debug_assertions".to_string()].into_iter().chain(features))
}

fn dependencies(described: &Crate, crates: &[Crate]) -> Value {
    let found = described
        .dependencies
        .iter()
        .filter(|label| !is_standard_library(label))
        .filter_map(|label| crates.iter().position(|candidate| &candidate.label == label))
        .map(|index| Value::Object(vec![member("crate", Value::Number(index.to_string())), member("name", text(&crates[index].name))]));
    Value::Array(found.collect())
}

fn crate_entry(described: &Crate, crates: &[Crate]) -> Value {
    let environment = described.environment.iter().map(|(name, value)| member(name, text(value))).collect();
    let source = Value::Object(vec![
        member("include_dirs", texts([described.directory.clone()])),
        member("exclude_dirs", Value::Array(Vec::new())),
    ]);
    Value::Object(vec![
        member("display_name", text(&described.name)),
        member("root_module", text(&described.root)),
        member("edition", text(&described.edition)),
        member("deps", dependencies(described, crates)),
        member("cfg", conditions(described)),
        member("env", Value::Object(environment)),
        member("is_workspace_member", Value::Bool(described.is_workspace_member())),
        member("source", source),
    ])
}

pub fn write(crates: &[Crate], sysroot: &str) -> String {
    let sysroot = sysroot.trim_end_matches('/');
    let document = Value::Object(vec![
        member("sysroot", text(sysroot)),
        member("sysroot_src", text(&format!("{sysroot}/{SYSROOT_SOURCE_BELOW_SYSROOT}"))),
        member("crates", Value::Array(crates.iter().map(|described| crate_entry(described, crates)).collect())),
    ]);
    let mut output = json::to_string(&document);
    output.push('\n');
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_graph::DEFAULT_EDITION;

    fn described(label: &str, dependencies: &[&str]) -> Crate {
        let name = label.rsplit(':').next().unwrap().to_string();
        Crate {
            label: label.to_string(),
            root: format!("/work/{name}/src/lib.rs"),
            directory: format!("/work/{name}"),
            name,
            dependencies: dependencies.iter().map(|label| label.to_string()).collect(),
            edition: DEFAULT_EDITION.to_string(),
            features: vec!["fast".to_string()],
            environment: Vec::new(),
            is_binary: false,
        }
    }

    #[test]
    fn names_dependencies_by_index_and_leaves_the_standard_library_to_the_sysroot() {
        let crates = vec![described("//libs/json:json", &[]), described("//core/findings:findings", &["//libs/json:json", "@rattle//library/std:std"])];
        let written = write(&crates, "/toolchain/");
        let document = json::parse(&written).unwrap();
        assert_eq!(document.get("sysroot_src").and_then(Value::as_str), Some("/toolchain/lib/rustlib/src/rust/library"));
        let entries = document.get("crates").and_then(Value::as_array).unwrap();
        let dependencies = entries[1].get("deps").and_then(Value::as_array).unwrap();
        assert_eq!(dependencies.len(), 1);
        assert_eq!(dependencies[0].get("crate").and_then(Value::as_u64), Some(0));
        assert_eq!(dependencies[0].get("name").and_then(Value::as_str), Some("json"));
        assert!(written.contains(r#""feature=\"fast\"""#));
    }
}
