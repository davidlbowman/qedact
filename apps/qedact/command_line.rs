use engine::{Detector, Policy};
use telemetry::log::fail;

pub fn exit_with_usage_error(error: &str) -> ! {
    eprintln!("{error}");
    std::process::exit(2)
}

pub type NextValue<'arguments> = &'arguments mut dyn FnMut() -> Result<String, String>;

pub fn each_argument(mut arguments: impl Iterator<Item = String>, usage: &str, take: &mut dyn FnMut(&str, NextValue) -> Result<bool, String>) -> Result<(), String> {
    while let Some(argument) = arguments.next() {
        if matches!(argument.as_str(), "-h" | "--help") {
            println!("{usage}");
            std::process::exit(0);
        }
        let mut value = || arguments.next().ok_or_else(|| format!("{argument} needs a value"));
        if !take(&argument, &mut value)? {
            return Err(format!("unknown argument {argument}\n\n{usage}"));
        }
    }
    Ok(())
}

pub fn detector_for(policy: &Policy, models_folder: Option<&str>, cached_texts: usize) -> Detector {
    Detector::load(policy, models_folder, cached_texts).unwrap_or_else(|error| fail(&error))
}
