use engine::{refuse_unknown_keys, string_array};
use json::Value;

use crate::policy_table::table_of_policy;

#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    pub team: String,
    pub contact: String,
}

struct PathPattern {
    segments: Vec<String>,
    directories_only: bool,
    direct_children_only: bool,
}

struct Rule {
    paths: Vec<PathPattern>,
    services: Vec<String>,
    owner: Option<Owner>,
}

#[derive(Default)]
pub struct Owners {
    code_roots: Vec<String>,
    rules: Vec<Rule>,
}

const ANY_DEPTH: &str = "**";
const LONGEST_MATCHED_PATH: usize = 1024;

fn wildcard_matches(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => (0..=text.len()).any(|skipped| wildcard_matches(rest, &text[skipped..])),
        Some((b'?', rest)) => !text.is_empty() && wildcard_matches(rest, &text[1..]),
        Some((b'\\', rest)) if !rest.is_empty() => text.first() == Some(&rest[0]) && wildcard_matches(&rest[1..], &text[1..]),
        Some((literal, rest)) => text.first() == Some(literal) && wildcard_matches(rest, &text[1..]),
    }
}

fn segments_match(pattern: &[String], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((first, rest)) if first == ANY_DEPTH => (0..=path.len()).any(|skipped| segments_match(rest, &path[skipped..])),
        Some((first, rest)) => !path.is_empty() && wildcard_matches(first.as_bytes(), path[0].as_bytes()) && segments_match(rest, &path[1..]),
    }
}

impl PathPattern {
    fn parse(pattern: &str) -> PathPattern {
        let directories_only = pattern.ends_with('/');
        let trimmed = pattern.trim_end_matches('/');
        let anchored = trimmed.starts_with('/') || trimmed.contains('/');
        let mut segments: Vec<String> = trimmed.trim_start_matches('/').split('/').map(str::to_string).collect();
        if !anchored {
            segments.insert(0, ANY_DEPTH.to_string());
        }
        let direct_children_only = segments.last().is_some_and(|last| last == "*");
        PathPattern { segments, directories_only, direct_children_only }
    }

    fn matches(&self, parts: &[&str]) -> bool {
        if self.direct_children_only {
            return segments_match(&self.segments, parts);
        }
        let longest_prefix = if self.directories_only { parts.len().saturating_sub(1) } else { parts.len() };
        (1..=longest_prefix).any(|prefix| segments_match(&self.segments, &parts[..prefix]))
    }
}

fn parts_of(path: &str) -> Vec<&str> {
    path.split('/').filter(|part| !part.is_empty()).collect()
}

fn path_of_code_location(code_location: &str) -> &str {
    let without_function = code_location.split(" (").next().unwrap_or(code_location);
    match without_function.rsplit_once(':') {
        Some((path, line)) if !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit()) => path,
        _ => without_function,
    }
}

fn required_text(rule: &Value, key: &str, setting: &str) -> Result<String, String> {
    match rule.get(key).map(Value::as_str) {
        Some(Some(text)) if !text.trim().is_empty() => Ok(text.trim().to_string()),
        _ => Err(format!("{setting}: {key} must be a non-empty string")),
    }
}

impl Rule {
    fn parse(rule: &Value, setting: &str) -> Result<Rule, String> {
        refuse_unknown_keys(Some(rule), setting, &["team", "contact", "paths", "services"])?;
        let paths = string_array(rule.get("paths"), &format!("{setting}.paths"))?;
        let services = string_array(rule.get("services"), &format!("{setting}.services"))?;
        if paths.is_empty() && services.is_empty() {
            return Err(format!("{setting} needs paths, services or both"));
        }
        let team = required_text(rule, "team", setting)?;
        let contact = match rule.get("contact") {
            None => String::new(),
            Some(_) => required_text(rule, "contact", setting)?,
        };
        Ok(Rule { paths: paths.iter().map(|path| PathPattern::parse(path)).collect(), services, owner: Some(Owner { team, contact }) })
    }
}

impl Owners {
    pub fn from_policy(policy_text: &str) -> Result<Owners, String> {
        let Some(table) = table_of_policy(policy_text, "owners")? else { return Ok(Owners::default()) };
        refuse_unknown_keys(Some(&table), "[owners]", &["code_roots", "rules"])?;
        let code_roots = string_array(table.get("code_roots"), "owners.code_roots")?;
        let listed_rules = match table.get("rules") {
            None => &[][..],
            Some(Value::Array(items)) => items.as_slice(),
            Some(_) => return Err("owners.rules must be an array of tables, as [[owners.rules]]".to_string()),
        };
        let rules = listed_rules.iter().enumerate().map(|(position, rule)| Rule::parse(rule, &format!("owners.rules[{position}]"))).collect::<Result<Vec<Rule>, String>>()?;
        Ok(Owners { code_roots, rules })
    }

    pub fn with_codeowners(self, codeowners_text: &str) -> Owners {
        let mut rules = Vec::new();
        for line in codeowners_text.lines() {
            let mut words = line.split_whitespace().take_while(|word| !word.starts_with('#'));
            let Some(pattern) = words.next() else { continue };
            let named: Vec<&str> = words.collect();
            let owner = named.first().map(|first| Owner { team: first.to_string(), contact: named.join(" ") });
            rules.push(Rule { paths: vec![PathPattern::parse(pattern)], services: Vec::new(), owner });
        }
        rules.extend(self.rules);
        Owners { code_roots: self.code_roots, rules }
    }

    fn relative_to_code_roots<'path>(&self, path: &'path str) -> &'path str {
        let longest_root = self.code_roots.iter().filter(|root| path.starts_with(root.as_str())).max_by_key(|root| root.len());
        let relative = longest_root.map_or(path, |root| &path[root.len()..]);
        relative.trim_start_matches("./")
    }

    pub fn owner_of(&self, service: &str, code_location: &str) -> Option<&Owner> {
        let path = self.relative_to_code_roots(path_of_code_location(code_location));
        let has_path = !path.is_empty() && path.len() <= LONGEST_MATCHED_PATH;
        let parts = if has_path { parts_of(path) } else { Vec::new() };
        let rule_matches = |rule: &&Rule| {
            let service_matches = rule.services.is_empty() || rule.services.iter().any(|listed| listed == service);
            let path_matches = rule.paths.is_empty() || (has_path && rule.paths.iter().any(|pattern| pattern.matches(&parts)));
            service_matches && path_matches
        };
        self.rules.iter().rev().find(rule_matches).and_then(|rule| rule.owner.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(text: &str) -> PathPattern {
        PathPattern::parse(text)
    }

    #[test]
    fn follows_the_codeowners_path_rules() {
        assert!(pattern("*.py").matches(&parts_of("clinic/labs/notify.py")));
        assert!(!pattern("*.py").matches(&parts_of("clinic/labs/notify.pyc")));
        assert!(pattern("labs/").matches(&parts_of("clinic/labs/notify.py")));
        assert!(!pattern("labs/").matches(&parts_of("clinic/labs")));
        assert!(pattern("labs").matches(&parts_of("clinic/labs")));
        assert!(pattern("/clinic/").matches(&parts_of("clinic/labs/notify.py")));
        assert!(!pattern("/labs/").matches(&parts_of("clinic/labs/notify.py")));
        assert!(pattern("clinic/labs").matches(&parts_of("clinic/labs/notify.py")));
        assert!(!pattern("labs/notify.py").matches(&parts_of("clinic/labs/notify.py")));
        assert!(pattern("docs/*").matches(&parts_of("docs/getting-started.md")));
        assert!(!pattern("docs/*").matches(&parts_of("docs/build-app/troubleshooting.md")));
        assert!(pattern("**/logs").matches(&parts_of("build/logs/deep/file.txt")));
        assert!(pattern("apps/**/render.py").matches(&parts_of("apps/a/b/render.py")));
        assert!(pattern("apps/**/render.py").matches(&parts_of("apps/render.py")));
        assert!(pattern("notify.?y").matches(&parts_of("clinic/notify.py")));
        assert!(pattern("*").matches(&parts_of("anything/at/all")));
    }

    #[test]
    fn finds_the_path_in_a_code_location() {
        assert_eq!(path_of_code_location("clinic/labs/notify.py:42 (notify_results_ready)"), "clinic/labs/notify.py");
        assert_eq!(path_of_code_location("clinic/labs/notify.py:42"), "clinic/labs/notify.py");
        assert_eq!(path_of_code_location("clinic/labs/notify.py"), "clinic/labs/notify.py");
        assert_eq!(path_of_code_location("C:\\app\\notify.py:7"), "C:\\app\\notify.py");
    }

    #[test]
    fn the_last_matching_rule_wins_as_in_codeowners() {
        let owners = Owners::default().with_codeowners(
            "# the clinic\n*       @acme/platform\n/clinic/labs/  @acme/labs  labs@example.org # lab results\n/clinic/labs/legacy/\n",
        );
        let labs = owners.owner_of("lab-results", "clinic/labs/notify.py:42 (notify_results_ready)").unwrap();
        assert_eq!(labs.team, "@acme/labs");
        assert_eq!(labs.contact, "@acme/labs labs@example.org");
        assert_eq!(owners.owner_of("api", "billing/eligibility.py:203").unwrap().team, "@acme/platform");
        assert_eq!(owners.owner_of("lab-results", "clinic/labs/legacy/old.py:1"), None);
    }

    #[test]
    fn leaves_paths_too_long_to_match_safely_unowned() {
        let owners = Owners::default().with_codeowners("**/a*a*a*a*a*b @acme/slow
");
        let long_path = format!("{}.py:1", "a/".repeat(LONGEST_MATCHED_PATH));
        assert_eq!(owners.owner_of("api", &long_path), None);
    }

    #[test]
    fn policy_rules_match_paths_services_or_both_and_come_after_codeowners() {
        let policy = r##"
[owners]
code_roots = ["/srv/app/", "/srv/"]

[[owners.rules]]
team = "patients"
contact = "#patients-oncall"
services = ["patient-portal"]

[[owners.rules]]
team = "billing"
paths = ["billing/"]

[[owners.rules]]
team = "portal-billing"
contact = "#portal-billing"
paths = ["billing/"]
services = ["patient-portal"]
"##;
        let owners = Owners::from_policy(policy).unwrap().with_codeowners("* @acme/platform\n");
        assert_eq!(owners.owner_of("patient-portal", "patients/repository.py:77").unwrap().team, "patients");
        assert_eq!(owners.owner_of("claims", "/srv/app/billing/eligibility.py:203").unwrap().team, "billing");
        assert_eq!(owners.owner_of("patient-portal", "/srv/app/billing/eligibility.py:203").unwrap().team, "portal-billing");
        assert_eq!(owners.owner_of("patient-portal", "").unwrap().team, "patients");
        assert_eq!(owners.owner_of("claims", ""), None);
        assert_eq!(owners.owner_of("claims", "elsewhere/job.py:1").unwrap().contact, "@acme/platform");
    }

    #[test]
    fn refuses_owner_rules_it_cannot_use() {
        assert!(Owners::from_policy("[owners]\nteams = []\n").is_err());
        assert!(Owners::from_policy("[[owners.rules]]\nteam = 'labs'\n").is_err());
        assert!(Owners::from_policy("[[owners.rules]]\nservices = ['labs']\n").is_err());
        assert!(Owners::from_policy("[[owners.rules]]\nteam = 'labs'\nservices = ['labs']\nsize = 3\n").is_err());
        assert!(Owners::from_policy("[detect]\nmin_length = 3\n").unwrap().rules.is_empty());
    }
}
