use std::io::Read;

use detection::read_policy;
use engine::{redact, Detector, Hit, Policy};
use telemetry::log::fail;

const USAGE: &str = "qedact check [--policy FILE] [--models DIR] [--low] [--types]

Checks a policy as qedact does before using it, examples included, then reads text from standard
input and shows what the policy finds in each line. Exits 1 and says why if the policy is refused.
  --policy FILE  the policy (QEDACT_POLICY, or /etc/qedact/qedact.toml)
  --models DIR   run the policy's name models too, from this folder; without it, only patterns, words
                 and keys are tried
  --low          also show what was found with a score too low to count, or of an ignored type
  --types        list the types the policy's patterns and words find, and read no text";

struct Options {
    policy_path: String,
    models_folder: Option<String>,
    shows_low_scores: bool,
    lists_types: bool,
}

fn parse_options(mut arguments: impl Iterator<Item = String>, default_policy_path: String) -> Result<Options, String> {
    let mut options = Options { policy_path: default_policy_path, models_folder: None, shows_low_scores: false, lists_types: false };
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or_else(|| format!("{argument} needs a value"));
        match argument.as_str() {
            "--policy" => options.policy_path = value()?,
            "--models" => options.models_folder = Some(value()?),
            "--low" => options.shows_low_scores = true,
            "--types" => options.lists_types = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => return Err(format!("unknown argument {argument}\n\n{USAGE}")),
        }
    }
    Ok(options)
}

fn described(hit: &Hit, line: &str) -> String {
    format!("{:<30} {:.2}  {:?}  ({})", hit.entity, hit.score, &line[hit.start..hit.end], hit.detector)
}

fn uncounted_hits(line: &str, policy: &Policy) -> Vec<Hit> {
    policy
        .recognizers
        .scan(line)
        .into_iter()
        .filter(|hit| !policy.accepts(hit.entity, hit.score))
        .map(|hit| Hit { start: hit.start, end: hit.end, entity: hit.entity.to_string(), score: hit.score, detector: hit.recognizer.to_string() })
        .collect()
}

fn report_line(line: &str, detector: &Detector, policy: &Policy, shows_low_scores: bool) -> String {
    let hits = detector.analyze(&[line.to_string()], policy).0.concat();
    let mut report = format!("{}\n", redact(line, &hits));
    for hit in &hits {
        report.push_str(&format!("    {}\n", described(hit, line)));
    }
    if shows_low_scores {
        for hit in uncounted_hits(line, policy) {
            let reason = if policy.ignores(&hit.entity) { "ignored" } else { "too low" };
            report.push_str(&format!("    {reason}: {}\n", described(&hit, line)));
        }
    }
    report
}

pub fn check(arguments: impl Iterator<Item = String>, default_policy_path: String) {
    let options = parse_options(arguments, default_policy_path).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    let policy = read_policy(&options.policy_path).unwrap_or_else(|error| {
        eprintln!("refused: {error}");
        std::process::exit(1);
    });
    eprintln!("{}: ok", options.policy_path);
    if options.lists_types {
        policy.recognizers.entities().iter().filter(|entity| !policy.ignores(entity)).for_each(|entity| println!("{entity}"));
        return;
    }
    let uncached = 0;
    let detector = match &options.models_folder {
        Some(folder) => Detector::new(&policy, folder, uncached).unwrap_or_else(|error| fail(&error)),
        None => Detector::patterns_only(uncached),
    };
    let mut text = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut text) {
        fail(&format!("standard input: {error}"));
    }
    for line in text.lines() {
        print!("{}", report_line(line, &detector, &policy, options.shows_low_scores));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_shown_redacted_with_what_was_found_and_what_scored_too_low() {
        let policy = Policy::parse("[[detect.types]]\nname = 'BADGE'\npatterns = ['\\bB-\\d{4}\\b', { regex = '\\b\\d{4}\\b', score = 0.1 }]").unwrap();
        let detector = Detector::patterns_only(0);
        let report = report_line("B-1234 on port 7731", &detector, &policy, true);
        assert!(report.starts_with("<BADGE> on port 7731\n"), "{report}");
        assert!(report.contains("0.90  \"B-1234\"  (policy.detect.types)") && report.contains("too low: BADGE"), "{report}");
        assert!(!report_line("port 7731", &detector, &policy, false).contains("too low"));
    }

    #[test]
    fn arguments_choose_the_policy_and_unknown_ones_are_refused() {
        let options = |arguments: &[&str]| parse_options(arguments.iter().map(|argument| argument.to_string()).collect::<Vec<_>>().into_iter(), "default".to_string());
        assert_eq!(options(&["--low"]).unwrap().policy_path, "default");
        assert_eq!(options(&["--policy", "mine.toml"]).unwrap().policy_path, "mine.toml");
        assert!(options(&["--policy"]).is_err() && options(&["--nope"]).is_err());
    }
}
