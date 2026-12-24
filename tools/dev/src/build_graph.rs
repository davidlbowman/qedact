use json::Value;

const DEFAULT_EDITION: &str = "2024";
const STANDARD_LIBRARY_PACKAGE: &str = "@rattle//library/";
const TEST_VARIANT_SUFFIX: &str = ".tests";
const HARNESS_MARKER: &str = "_harness";

#[derive(Clone, Debug, PartialEq)]
pub struct Crate {
    pub label: String,
    pub name: String,
    pub root: String,
    pub directory: String,
    pub dependencies: Vec<String>,
    pub edition: String,
    pub features: Vec<String>,
    pub environment: Vec<(String, String)>,
    pub is_binary: bool,
}

impl Crate {
    pub fn is_workspace_member(&self) -> bool {
        self.label.starts_with("//")
    }
}

pub fn path_inside<'path>(path: &'path str, workspace: &str) -> Option<&'path str> {
    path.strip_prefix(workspace).map(|inside| inside.trim_start_matches('/'))
}

pub fn is_standard_library(label: &str) -> bool {
    label.starts_with(STANDARD_LIBRARY_PACKAGE)
}

fn target_name(label: &str) -> &str {
    label.rsplit(':').next().unwrap_or(label)
}

fn is_harness(label: &str) -> bool {
    target_name(label).contains(HARNESS_MARKER)
}

fn attribute<'rule>(rule: &'rule Value, name: &str) -> Option<&'rule Value> {
    rule.get("attribute")?.as_array()?.iter().find(|candidate| candidate.get("name").and_then(Value::as_str) == Some(name))
}

fn string_attribute(rule: &Value, name: &str) -> Option<String> {
    let text = attribute(rule, name)?.get("stringValue")?.as_str()?;
    if text.is_empty() { None } else { Some(text.to_string()) }
}

fn string_list_attribute(rule: &Value, name: &str) -> Vec<String> {
    let Some(values) = attribute(rule, name).and_then(|found| found.get("stringListValue")).and_then(Value::as_array) else {
        return Vec::new();
    };
    values.iter().filter_map(Value::as_str).map(str::to_string).collect()
}

fn string_dictionary_attribute(rule: &Value, name: &str) -> Vec<(String, String)> {
    let Some(entries) = attribute(rule, name).and_then(|found| found.get("stringDictValue")).and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| Some((entry.get("key")?.as_str()?.to_string(), entry.get("value")?.as_str()?.to_string())))
        .collect()
}

fn package_directory(location: &str, resolve: &dyn Fn(&str) -> String) -> String {
    let build_file = location.split(':').next().unwrap_or(location);
    let directory = build_file.rsplit_once('/').map(|(directory, _)| directory).unwrap_or(".");
    resolve(directory)
}

fn read_rule(line: &str, resolve: &dyn Fn(&str) -> String) -> Result<Option<Crate>, String> {
    let document = json::parse(line).map_err(|error| format!("a query line is not JSON: {}", error.reason))?;
    let Some(rule) = document.get("rule") else { return Ok(None) };
    let rule_class = rule.get("ruleClass").and_then(Value::as_str).unwrap_or_default();
    if rule_class != "_library" && rule_class != "_binary" {
        return Ok(None);
    }
    let Some(root) = string_attribute(rule, "root") else { return Ok(None) };
    let label = rule.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
    let location = rule.get("location").and_then(Value::as_str).unwrap_or_default();
    let directory = package_directory(location, resolve);
    Ok(Some(Crate {
        name: target_name(&label).to_string(),
        root: format!("{directory}/{}", target_name(&root)),
        directory,
        dependencies: string_list_attribute(rule, "deps"),
        edition: string_attribute(rule, "crate_edition").unwrap_or_else(|| DEFAULT_EDITION.to_string()),
        features: string_list_attribute(rule, "crate_features"),
        environment: string_dictionary_attribute(rule, "crate_env"),
        is_binary: rule_class == "_binary",
        label,
    }))
}

fn add_missing(into: &mut Vec<String>, from: &[String]) {
    for label in from {
        if !into.contains(label) {
            into.push(label.clone());
        }
    }
}

pub fn read(query: &str, resolve: &dyn Fn(&str) -> String) -> Result<Vec<Crate>, String> {
    let mut crates: Vec<Crate> = Vec::new();
    let mut test_dependencies: Vec<(String, Vec<String>)> = Vec::new();
    for line in query.lines().filter(|line| !line.trim().is_empty()) {
        let Some(read) = read_rule(line, resolve)? else { continue };
        if is_standard_library(&read.label) || is_harness(&read.label) {
            continue;
        }
        match read.label.strip_suffix(TEST_VARIANT_SUFFIX) {
            Some(base) => test_dependencies.push((base.to_string(), read.dependencies)),
            None => crates.push(read),
        }
    }
    for (base, dependencies) in &test_dependencies {
        if let Some(found) = crates.iter_mut().find(|candidate| &candidate.label == base) {
            add_missing(&mut found.dependencies, dependencies);
        }
    }
    crates.sort_by(|left, right| left.label.cmp(&right.label));
    Ok(crates)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn library(label: &str, directory: &str, dependencies: &[&str]) -> Crate {
        Crate {
            label: label.to_string(),
            name: target_name(label).to_string(),
            root: format!("{directory}/src/lib.rs"),
            directory: directory.to_string(),
            dependencies: dependencies.iter().map(|label| label.to_string()).collect(),
            edition: DEFAULT_EDITION.to_string(),
            features: Vec::new(),
            environment: Vec::new(),
            is_binary: false,
        }
    }

    const LIBRARY: &str = r#"{"type":"RULE","rule":{"name":"//core/findings:findings","ruleClass":"_library","location":"/work/core/findings/BUILD.bazel:3:15","attribute":[{"name":"root","stringValue":"//core/findings:src/lib.rs"},{"name":"deps","stringListValue":["@rattle//library/core:core","//libs/json:json","@rattle//library/std:std"]},{"name":"crate_edition","stringValue":""},{"name":"crate_env","stringDictValue":[{"key":"VERSION","value":"1"}]}]}}"#;
    const TESTS: &str = r#"{"type":"RULE","rule":{"name":"//core/findings:findings.tests","ruleClass":"_library","location":"/work/core/findings/BUILD.bazel:3:15","attribute":[{"name":"root","stringValue":"//core/findings:src/lib.rs"},{"name":"deps","stringListValue":["//libs/json:json","//libs/hex:hex"]}]}}"#;
    const HARNESS: &str = r#"{"type":"RULE","rule":{"name":"//core/findings:tests_harness","ruleClass":"_binary","location":"/work/core/findings/BUILD.bazel:3:15","attribute":[{"name":"root","stringValue":"//core/findings:harness.rs"}]}}"#;
    const STANDARD: &str = r#"{"type":"RULE","rule":{"name":"@rattle//library/std:std","ruleClass":"_library","location":"/rattle/library/std/BUILD.bazel:3:1","attribute":[{"name":"root","stringValue":"@rattle//library/std:lib.rt"}]}}"#;

    fn identity(directory: &str) -> String {
        directory.to_string()
    }

    #[test]
    fn reads_a_crate_and_folds_in_its_test_dependencies() {
        let query = [LIBRARY, TESTS, HARNESS, STANDARD].join("\n");
        let crates = read(&query, &identity).unwrap();
        assert_eq!(crates.len(), 1);
        let found = &crates[0];
        assert_eq!(found.name, "findings");
        assert_eq!(found.root, "/work/core/findings/src/lib.rs");
        assert_eq!(found.edition, DEFAULT_EDITION);
        assert_eq!(found.environment, vec![("VERSION".to_string(), "1".to_string())]);
        assert!(found.dependencies.contains(&"//libs/hex:hex".to_string()));
        assert_eq!(found.dependencies.iter().filter(|label| label.as_str() == "//libs/json:json").count(), 1);
        assert!(found.is_workspace_member());
    }
}
