use engine::{Detector, Policy};
use telemetry::log::fail;

pub fn exit_with_usage_error(error: &str) -> ! {
    eprintln!("{error}");
    std::process::exit(2)
}

pub fn detector_for(policy: &Policy, models_folder: Option<&str>, cached_texts: usize) -> Detector {
    Detector::load(policy, models_folder, cached_texts).unwrap_or_else(|error| fail(&error))
}
